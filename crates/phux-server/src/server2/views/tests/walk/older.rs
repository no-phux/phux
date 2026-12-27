//! A client asks for a picture of its own while others come for everybody.

use phux_resource::creator::{Size, SizeUnit};

use super::*;

/// One view, and a creator that leaves something out of each picture that
/// nobody asked for in a way of their own.
struct Asking(Play);

impl Asking {
    /// It has its first picture, and asks for one with everything.
    async fn new(reads: bool) -> Got<Self> {
        let mut asking = Self::opened()?;
        settle().await;
        asking.draws()?;
        settle().await;
        if reads {
            assert_eq!(asking.reads()?, ["short"]);
        }
        asking.ups();
        Ok(asking)
    }

    fn opened() -> Got<Self> {
        let mut play = Play::new()?;
        play.client = play.joins()?;
        play.opens(play.client.id)?;
        Ok(Self(play))
    }

    fn ups(&self) {
        let id = self.0.client.id;
        let all = Bytes::from_static(b"all");
        self.0.host.with(|server, _| server.view_up(id, all));
    }

    /// The creator answers the newest request.
    fn draws(&self) -> Tested {
        self.0.arrives(self.0.seq)
    }

    fn everybody_gets_one(&self, why: CutWhy) -> Tested {
        let cut = picture(self.0.seq, false)?;
        self.0.shows(Item::Cut { why, cut })
    }

    fn ends(&self) {
        let RunAt { block, run, .. } = self.0.at;
        let why = EndWhy::RunEnded;
        self.0
            .host
            .with(|server, _| server.end_views(block, Some(run), why));
    }

    /// The client reads all that waits for it.
    fn reads(&mut self) -> Got<Vec<&'static str>> {
        let client = &mut self.0.client;
        let mut bytes = BytesMut::new();
        while client.written.pull(&mut bytes) {}
        if client.written.wrote(bytes.len()) {
            let id = client.id.0;
            self.0.host.with(|server, _| server.caught_up(id));
        }
        let mut all = Vec::new();
        while let Some(frame) = split_frame(&mut bytes)? {
            let frame = frame.freeze();
            let wire::FromServer::Client(message) = wire::FromServer::decode(&frame)? else {
                return Err("that is for creators".into());
            };
            match message {
                ToClient::CutBegin(cut) if cut.leaves_out == Some(true) => all.push("short"),
                ToClient::CutBegin(_) => all.push("whole"),
                ToClient::ViewEnd(_) => all.push("end"),
                _ => {}
            }
        }
        Ok(all)
    }

    /// What it reads once the creator has answered.
    async fn gets(&mut self) -> Got<Vec<&'static str>> {
        settle().await;
        self.draws()?;
        settle().await;
        self.reads()
    }
}

#[tokio::test(start_paused = true)]
async fn an_own_picture_comes_after_one_for_everybody() -> Tested {
    let comes = async {
        let mut asking = Asking::new(true).await?;
        asking.everybody_gets_one(CutWhy::Resized)?;
        assert_eq!(asking.reads()?, ["short"]);
        assert_eq!(asking.gets().await?, ["whole"]);
        Ok(())
    };
    LocalSet::new().run_until(comes).await
}

/// Everybody gets a last picture right before the program is gone.
#[tokio::test(start_paused = true)]
async fn a_view_ends_with_the_picture_that_was_asked_for() -> Tested {
    let ends = async {
        let mut asking = Asking::new(true).await?;
        asking.everybody_gets_one(CutWhy::Final)?;
        asking.ends();
        assert_eq!(asking.reads()?, ["short"]);
        assert_eq!(asking.gets().await?, ["whole", "end"]);

        // The program is gone, and the view has no picture yet.
        let mut asking = Asking::opened()?;
        asking.ends();
        asking.ups();
        assert_eq!(asking.gets().await?, ["whole", "end"]);
        Ok(())
    };
    LocalSet::new().run_until(ends).await
}

/// The last picture would only take away what it leaves out.
#[tokio::test(start_paused = true)]
async fn who_has_all_of_it_gets_no_last_picture() -> Tested {
    let ends = async {
        let mut asking = Asking::new(true).await?;
        assert_eq!(asking.gets().await?, ["whole"]);
        asking.everybody_gets_one(CutWhy::Final)?;
        assert_eq!(asking.reads()?, [""; 0]);
        // A size that it was not told yet is something new.
        let size = Some(Size {
            width: 100,
            height: 30,
            unit: SizeUnit::Cells,
            cell: None,
            scale: None,
        });
        let cut = Cut {
            size,
            ..picture(asking.0.seq, false)?
        };
        let why = CutWhy::Final;
        asking.0.shows(Item::Cut { why, cut })?;
        asking.ends();
        assert_eq!(asking.reads()?, ["short", "end"]);
        Ok(())
    };
    LocalSet::new().run_until(ends).await
}

/// A creator may say everything only once it is over.
#[tokio::test(start_paused = true)]
async fn who_lacks_something_gets_a_last_picture_that_has_it() -> Tested {
    let ends = async {
        let mut asking = Asking::opened()?;
        assert_eq!(asking.gets().await?, ["short"]);
        asking.everybody_gets_one(CutWhy::Final)?;
        assert_eq!(asking.reads()?, [""; 0]);
        let cut = picture(asking.0.seq, true)?;
        let why = CutWhy::Final;
        asking.0.shows(Item::Cut { why, cut })?;
        assert_eq!(asking.reads()?, ["whole"]);
        Ok(())
    };
    LocalSet::new().run_until(ends).await
}

/// The picture is there while the client still reads the one before.
#[tokio::test(start_paused = true)]
async fn an_own_picture_comes_once_there_is_room() -> Tested {
    let comes = async {
        for ends in [false, true] {
            let mut asking = Asking::new(false).await?;
            settle().await;
            asking.draws()?;
            settle().await;
            if ends {
                asking.ends();
            }
            assert_eq!(asking.reads()?, ["short"]);
            let whole: &[&str] = if ends { &["whole", "end"] } else { &["whole"] };
            assert_eq!(asking.gets().await?, whole);
        }
        Ok(())
    };
    LocalSet::new().run_until(comes).await
}
