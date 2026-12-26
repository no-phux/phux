//! What a search gives, when rights go while it looks.

use std::cell::RefCell;
use std::sync::Arc;

use phux_core::block::{FlavorName, Opaque};
use phux_creator_kit::toy::Echo;
use phux_protocol::search::TextBlock;
use phux_protocol::v2::host::{SearchAsked, TextAsked};
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, BlockPort, Call, CallFailed, Creator, CreatorPort, Declaration,
    Gone, Input, InputVerdict, Local, OpenView, Refused, Resume, Review, Size, Start, StartFailed,
    Started, Stop, ViewFailed, ViewStart,
};

use super::*;
use crate::server2::search;

const PAGES: &str = "toy.pages";

/// What happens once, while this block is read.
type Meanwhile = (BlockKey, Box<dyn FnOnce()>);

thread_local! {
    static MEANWHILE: RefCell<Option<Meanwhile>> = const { RefCell::new(None) };
}

/// Every block of it has the one line `a page`, in the method that `Echo` has.
#[derive(Debug, Default)]
struct Pages(Echo);

impl Creator for Pages {
    fn declare(&self) -> Declaration {
        let mut said = self.0.declare();
        said.name = PAGES.parse().unwrap_or(said.name);
        said
    }

    fn registered(&self, core: CreatorPort) {
        self.0.registered(core);
    }

    fn start(&self, start: Start, _: BlockPort) -> Local<Result<Started, StartFailed>> {
        let started = Started {
            io: Arc::new(Page(start.block.block)),
            fast: None,
            proc: None,
        };
        Box::pin(async { Ok(started) })
    }

    fn review(
        &self,
        flavor: &FlavorName,
        saved: &Opaque,
        kept: Option<&Opaque>,
    ) -> Result<Review, Refused> {
        self.0.review(flavor, saved, kept)
    }

    fn resume(&self, resume: Resume, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        self.0.resume(resume, core)
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        self.0.call(call)
    }
}

#[derive(Debug)]
struct Page(BlockKey);

impl BlockIo for Page {
    fn input(&self, _: Input) -> Option<InputVerdict> {
        Some(InputVerdict::NotTaken)
    }

    fn resize(&self, _: Size) -> Result<(), Refused> {
        Ok(())
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        let block = self.0;
        Box::pin(async move {
            let due = MEANWHILE.with_borrow_mut(|due| due.take_if(|due| due.0 == block));
            if let Some((_, happens)) = due {
                happens();
            }
            let asked = serde_json::from_slice::<TextAsked>(&call.args.bytes);
            let is_first = asked.is_ok_and(|asked| asked.up == 0);
            let text = TextBlock {
                text: "a page\n".to_owned(),
                starts: if is_first { vec![0] } else { Vec::new() },
                up: u32::from(!is_first),
                last: 1,
            };
            Ok(Opaque {
                format: call.args.format,
                bytes: serde_json::to_vec(&text).unwrap_or_default().into(),
            })
        })
    }

    fn answer(&self, _: Answer) -> Local<AnswerVerdict> {
        Box::pin(async { AnswerVerdict::TooLate })
    }

    fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
        Box::pin(async { Ok(None) })
    }

    fn stop(&self, _: Stop) {}

    fn closed(&self, _: Gone) {}

    fn view(&self, _: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        Box::pin(async { Err(ViewFailed::NoFormat) })
    }
}

/// The guest loses the first block while the second is read.
#[tokio::test(start_paused = true)]
async fn a_search_gives_nothing_of_what_was_taken_away() -> Tested {
    let looks = async {
        let place = Place::new().await?;
        place.hold(PAGES, Arc::new(Pages::default())).await?;
        let (first, second) = (
            place.block(PAGES, place.ours).await?,
            place.block(PAGES, place.ours).await?,
        );
        let guest = place.guest(&[&format!("observe@session:{}", place.ours)])?;
        let ask = SearchAsked {
            panes: vec![guest.here(first), guest.here(second)],
            text: "page".to_owned(),
            exact: false,
            each: 5,
            limit: 5,
            after: None,
        };
        let hits = async || {
            let page = search::page(&place.host, guest.id, &ask).await;
            page.hits.iter().map(|hit| hit.pane).collect::<Vec<_>>()
        };
        assert_eq!(hits().await, [0, 1]);

        let less = scoped_grant(
            &parse_scopes(&[&format!("observe@resource:{second}")]),
            None,
        )?;
        let (host, id) = (place.host.clone(), guest.id);
        let takes = move || {
            host.with(|server, _| {
                let rights = Rights::new(&less, false, &server.known);
                if let Some(one) = server.clients.get_mut(&id) {
                    one.rights = rights;
                }
            });
        };
        MEANWHILE.set(Some((second, Box::new(takes))));
        assert_eq!(hits().await, [1]);
        assert!(MEANWHILE.take().is_none());
        Ok(())
    };
    LocalSet::new().run_until(looks).await
}
