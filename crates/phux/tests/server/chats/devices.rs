//! Which agents a device adds to a chat of its own.

use phux_chat::{ADD, After, CHAT, CREATOR, MEMBER, OPTIONS, Page, READ, READ_ARGS};
use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::OperationId;
use phux_core::block::{BlockKey, FlavorRef, Opaque};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{BlockCall, BlockRead, FromClient, Target};
use phux_protocol::v2::server::{Failed, ToClient};
use serde_json::{Value, json};

use crate::client::{Client, rand_bytes, same};
use crate::door::Door;
use crate::guests::Tested;
use crate::life::made;
use crate::page::at;
use crate::page::guest::Host;
use crate::phone::PHONE;
use crate::server::until;

/// A device and its chat, in the session that it has.
struct Chat {
    device: Client,
    block: BlockKey,
}

impl Chat {
    fn of(host: &Host, mut device: Client) -> Tested<Self> {
        let made_by = FlavorRef {
            creator: CREATOR.parse()?,
            flavor: CHAT.parse()?,
            from: None,
            base: None,
        };
        let options = Opaque {
            format: OPTIONS.into(),
            bytes: b"{}".as_slice().into(),
        };
        let tab = OpenTab::of(Opening::new(made_by, options));
        let opened = device.done(&Request::open_tab(host.session, None, &tab));
        let block = made(&opened);
        Ok(Self { device, block })
    }

    fn adds(&mut self, args: &Value) -> Result<ToClient, Failed> {
        let to = at(&self.device, self.block);
        self.device.ask(|request_id| add(to, request_id, args))
    }

    /// Why it can't add that one.
    fn may_not_add(&mut self, args: &Value) -> Tested<String> {
        let failed = self
            .adds(args)
            .err()
            .ok_or_else(|| format!("added {args}"))?;
        Ok(failed.message)
    }

    /// Where the letters of the chat go.
    fn members(&mut self) -> Tested<Vec<String>> {
        let to = at(&self.device, self.block);
        let args = serde_json::to_vec(&After::default())?;
        let read = self.device.ask(|request_id| {
            let read = BlockRead {
                request_id,
                caller: None,
                to: Box::new(Target::Block(to)),
                method: READ.to_owned(),
                args: wire::Opaque::new(READ_ARGS, args),
                asked_by: None,
            };
            read.into()
        });
        let Ok(ToClient::BlockResult(read)) = read else {
            return Err(format!("{read:?}").into());
        };
        let page: Page = serde_json::from_slice(&read.result.bytes)?;
        Ok(page.members.into_iter().map(|member| member.at).collect())
    }
}

fn add(to: wire::BlockRef, request_id: u32, args: &Value) -> FromClient {
    let call = BlockCall {
        request_id,
        caller: None,
        to: Box::new(Target::Block(to)),
        method: ADD.to_owned(),
        args: wire::Opaque::new(MEMBER, args.to_string().into_bytes()),
        operation: same(&OperationId::from_bytes(rand_bytes())),
        confirm: None,
        within_ms: None,
        asked_by: None,
    };
    call.into()
}

/// A pane that nobody types in: its key and its number.
fn pane(host: &Host, args: &[&str]) -> Tested<(Value, String)> {
    let made = host.here.phux(&[args, &["--", "cat"]].concat())?.json();
    let number = format!("@{}", made["terminal_id"]);
    let shown = host.here.phux(&["resource", "show", "--json", &number])?;
    Ok((shown.json()["block"]["id"].clone(), number))
}

/// The number is easy to guess, so it counts for nothing: the server says it.
#[test]
fn a_device_adds_only_whom_it_may_type_to() -> Tested {
    let host = Host::new(&["/no/such/browser".to_owned()])?;
    let (theirs, number) = pane(&host, &["new", "--json", "-s", "other"])?;
    let (own, own_number) = pane(&host, &["spawn", "--json", "--session", "work"])?;
    let all = format!("*@session:{}", host.session);
    let narrow = host.device("one session", &[&all]);
    let looks = host.device("and the list", &[&all, "inventory,observe@host"]);

    let mut chat = Chat::of(&host, narrow)?;
    let made_up = BlockKey::from_bytes(rand_bytes()).to_string();
    let hidden = chat.may_not_add(&json!({"block": theirs, "at": number}))?;
    // As one that is not there at all.
    assert_eq!(
        chat.may_not_add(&json!({"block": made_up, "at": number}))?,
        hidden
    );
    let no_key = chat.may_not_add(&json!({"at": own_number}))?;
    assert!(no_key.contains("the key of a block"), "{no_key}");
    assert!(chat.members()?.is_empty());
    let own = json!({"block": own, "at": number});
    chat.adds(&own).map_err(|why| why.message)?;
    assert_eq!(chat.members()?, [own_number]);

    let mut chat = Chat::of(&host, looks)?;
    let seen = chat.may_not_add(&json!({"block": theirs, "at": number}))?;
    assert_ne!(seen, hidden);
    assert!(chat.members()?.is_empty());

    // The owner's phone types there too.
    let mut chat = Chat::of(&host, host.device("phone", &[PHONE]))?;
    let added = chat.adds(&json!({"block": theirs, "at": number}));
    added.map_err(|why| why.message)?;
    assert_eq!(chat.members()?, [number]);
    Ok(())
}

/// Only class-specific input may be held. This creator's add method instead
/// needs a signal on the named pane, so the owner must approve that pane.
fn room(host: &Host) -> Tested<(Door, BlockKey)> {
    use crate::creators::{announce, block_id, declaration, list_done};

    let mut door = Door::open(&host.here.socket());
    let mut declared = declaration("acme.rooms");
    declared["flavors"][0]["methods"] = json!([{
        "name": ADD, "effect": "write", "need": {"verbs": ["organize"]},
        "names": {"arg": "block", "need": {"verbs": ["signal"]}},
        "repeat": "once", "timeout_ms": 30000,
    }]);
    let register = json!({"type": "creator_register", "declaration": declared});
    door.send_line(&register.to_string());
    let ready = door.until_type("creator_ready");
    let mut room: Value = serde_json::from_str(&announce(&ready, "one", "Room", "work"))?;
    room["announce"]["reach"] = json!("granted");
    door.send_line(&room.to_string());
    let room = block_id(&door.until_type("block_announced")).parse()?;
    door.send_line(&list_done(&ready));
    Ok((door, room))
}

/// The owner approves the actual pane, whatever number came with it.
#[test]
fn the_owner_is_asked_about_the_one_that_is_added() -> Tested {
    let host = Host::new(&["/no/such/browser".to_owned()])?;
    let (theirs, number) = pane(&host, &["new", "--json", "-s", "other"])?;
    let (_, own) = pane(&host, &["spawn", "--json", "--session", "work"])?;
    let (mut door, room) = room(&host)?;
    let all = format!("*@session:{}", host.session);
    let mut device = host.device("asks first", &[&all, "inventory,observe,?signal@host"]);
    let args = json!({"block": theirs, "at": own});
    device.send(add(at(&device, room), 1_000, &args));
    let asked = until("something waits", || {
        let listed = host.here.phux(&["approvals", "--json"]).ok()?.json();
        listed["approvals"].as_array()?.first().cloned()
    });
    let says = asked["says"].as_str().ok_or("no words")?;
    assert!(says.contains(&number), "{asked}");
    assert!(!says.contains(&own), "{asked}");
    let subject = format!("resource:{}", theirs.as_str().ok_or("no key")?);
    let subjects = asked["subjects"].as_array().ok_or("no subjects")?;
    assert!(subjects.contains(&json!(subject)), "{asked}");
    assert!(door.is_quiet());
    let id = asked["id"].as_str().ok_or("no id")?;
    host.here.does(&["approve", "--yes", id])?;
    let call = door.until_type("block_call");
    assert_eq!(call["call"]["names"]["block"], theirs);
    assert_eq!(format!("@{}", call["call"]["names"]["alias"]), number);
    Ok(())
}
