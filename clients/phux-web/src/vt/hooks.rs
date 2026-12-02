//! JS callbacks installed in the engine's function table: the bell and the
//! snapshot decoder's reader.

use std::{cell::RefCell, rc::Rc};

use js_sys::{Function, Object, Reflect, Uint8Array, WebAssembly};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use super::NativeCodecError;
use super::abi::{BELL_TRAMPOLINE_WASM, READER_TRAMPOLINE_WASM};

/// Put a JS callback in the engine's function table, the only place the
/// engine's C callbacks can point. `trampoline` is a one-function module that
/// re-exports its import `e.f` with the C signature, since a `funcref` table
/// accepts only wasm functions. `None` when the host cannot (the table does
/// not grow).
fn install_table_function(exports: &JsValue, trampoline: &[u8], callback: &JsValue) -> Option<u32> {
    let table: WebAssembly::Table = Reflect::get(exports, &"__indirect_function_table".into())
        .ok()?
        .dyn_into()
        .ok()?;
    let host = Object::new();
    Reflect::set(&host, &"f".into(), callback).ok()?;
    let imports = Object::new();
    Reflect::set(&imports, &"e".into(), &host).ok()?;
    let module = WebAssembly::Module::new(&Uint8Array::from(trampoline)).ok()?;
    let instance = WebAssembly::Instance::new(&module, &imports).ok()?;
    let function: Function = Reflect::get(&instance.exports(), &"f".into())
        .ok()?
        .dyn_into()
        .ok()?;
    let table_index = table.grow(1).ok()?;
    table.set(table_index, &function).ok()?;
    Some(table_index)
}

/// The engine's bell callback: a table slot calling back into Rust, which
/// records the handle of each terminal that rang until it is taken.
pub(super) struct BellHook {
    pub(super) table_index: u32,
    rang: Rc<RefCell<Vec<u32>>>,
    _callback: Closure<dyn FnMut(u32, u32)>,
}

impl BellHook {
    /// Install the callback in the engine's function table. `None` when the
    /// host cannot: terminals then never ring.
    pub(super) fn install(exports: &JsValue) -> Option<Self> {
        let rang = Rc::new(RefCell::new(Vec::new()));
        let record = Rc::clone(&rang);
        let callback = Closure::<dyn FnMut(u32, u32)>::new(move |terminal: u32, _userdata: u32| {
            let mut rang = record.borrow_mut();
            if !rang.contains(&terminal) {
                rang.push(terminal);
            }
        });
        let table_index = install_table_function(
            exports,
            &BELL_TRAMPOLINE_WASM,
            callback.as_ref().unchecked_ref(),
        )?;
        Some(Self {
            table_index,
            rang,
            _callback: callback,
        })
    }

    pub(super) fn take(&self, terminal: u32) -> bool {
        let mut rang = self.rang.borrow_mut();
        let before = rang.len();
        rang.retain(|&handle| handle != terminal);
        rang.len() != before
    }
}

/// Bytes the snapshot decoder may read during one engine call.
#[derive(Default)]
struct StagedSource {
    bytes: Vec<u8>,
    offset: usize,
}

/// The official GHOSTSNP decoder exports plus the one reader every decoder
/// shares. The engine reads only synchronously inside `ready`/`next`, so a
/// decoder lends its staged unit to `source` for exactly that call.
pub(super) struct SnapshotAbi {
    pub(super) decoder_new: Function,
    pub(super) decoder_free: Function,
    pub(super) decoder_set: Function,
    pub(super) decoder_get: Function,
    pub(super) decoder_ready: Function,
    pub(super) decoder_next: Function,
    pub(super) reader_index: u32,
    source: Rc<RefCell<StagedSource>>,
    _reader: Closure<dyn FnMut(u32, u32, u32, u32) -> u32>,
}

impl SnapshotAbi {
    /// Bind the decoder exports and install the reader. `None` when any is
    /// missing or the host cannot install the reader: the browser then
    /// advertises synthesized VT only.
    pub(super) fn install(exports: &JsValue, memory: &WebAssembly::Memory) -> Option<Self> {
        let f = |name: &str| -> Option<Function> {
            Reflect::get(exports, &JsValue::from_str(name))
                .ok()?
                .dyn_into()
                .ok()
        };
        let source = Rc::new(RefCell::new(StagedSource::default()));
        let staged = Rc::clone(&source);
        let memory = memory.clone();
        // `GhosttyReaderFn(userdata, buffer, capacity, out_read) -> bool`.
        // Returning the staged unit's end as end-of-file is what makes a
        // truncated unit fail closed instead of waiting for more bytes.
        let reader = Closure::<dyn FnMut(u32, u32, u32, u32) -> u32>::new(
            move |_userdata: u32, buffer: u32, capacity: u32, out_read: u32| {
                let Ok(mut source) = staged.try_borrow_mut() else {
                    return 0;
                };
                let remaining = source.bytes.len() - source.offset;
                let len = remaining.min(capacity as usize);
                let view = Uint8Array::new(&memory.buffer());
                view.subarray(buffer, buffer + len as u32)
                    .copy_from(&source.bytes[source.offset..source.offset + len]);
                for (index, byte) in (len as u32).to_le_bytes().into_iter().enumerate() {
                    view.set_index(out_read + index as u32, byte);
                }
                source.offset += len;
                1
            },
        );
        let decoder_new = f("ghostty_snapshot_decoder_new")?;
        let decoder_free = f("ghostty_snapshot_decoder_free")?;
        let decoder_set = f("ghostty_snapshot_decoder_set")?;
        let decoder_get = f("ghostty_snapshot_decoder_get")?;
        let decoder_ready = f("ghostty_snapshot_decoder_ready")?;
        let decoder_next = f("ghostty_snapshot_decoder_next")?;
        let reader_index = install_table_function(
            exports,
            &READER_TRAMPOLINE_WASM,
            reader.as_ref().unchecked_ref(),
        )?;
        Some(Self {
            decoder_new,
            decoder_free,
            decoder_set,
            decoder_get,
            decoder_ready,
            decoder_next,
            reader_index,
            source,
            _reader: reader,
        })
    }

    /// Run one decoder call over exactly `unit`, then release it. Returns
    /// the call's status and how many bytes the engine read.
    pub(super) fn with_source(
        &self,
        unit: Vec<u8>,
        call: impl FnOnce() -> Result<i32, NativeCodecError>,
    ) -> (Result<i32, NativeCodecError>, usize, usize) {
        let len = unit.len();
        *self.source.borrow_mut() = StagedSource {
            bytes: unit,
            offset: 0,
        };
        let status = call();
        let consumed = std::mem::take(&mut *self.source.borrow_mut()).offset;
        (status, consumed, len)
    }
}
