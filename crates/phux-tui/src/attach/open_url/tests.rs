use super::*;
use crate::test_util::{press, press_mods, rendered};

const LINK: &str = "https://id.example/auth?redirect_uri=http%3A%2F%2Flocalhost%3A8085%2F";

fn pane() -> ResourceId {
    ResourceId::local(7)
}

/// A prompt for `url` that has been on screen, untouched, since `now`.
fn prompt(url: &str, now: Instant) -> (OpenUrlOverlay, SharedOpenUrls) {
    let urls = SharedOpenUrls::default();
    let link = urls
        .borrow_mut()
        .on_request(&pane(), 3, url, now)
        .expect("asks");
    let overlay = OpenUrlOverlay::new(
        (pane(), 3, link),
        ("mini", "work", Some("mini")),
        Rc::clone(&urls),
        now,
        &Theme::default(),
    );
    rendered(&overlay, 80, 24);
    overlay.quiet.set(Some(now));
    (overlay, urls)
}

fn answers(urls: &SharedOpenUrls) -> Vec<Option<String>> {
    urls.borrow_mut()
        .take_answers()
        .into_iter()
        .map(|answer| {
            assert_eq!((answer.terminal, answer.id), (pane(), 3));
            answer.link.map(|link| link.as_str().to_owned())
        })
        .collect()
}

#[test]
fn it_names_the_machine_pane_site_and_the_whole_link() {
    let (overlay, _urls) = prompt(LINK, Instant::now());
    let text = rendered(&overlay, 80, 24);
    let flat: String = text.split(['│', '\n']).map(str::trim).collect();
    for needle in [
        "pane 7 in work on mini asks to open this link here:",
        "id.example",
        LINK,
        "It comes back to port 8085 on this machine.",
        "Opening it forwards that port from mini first.",
        "o open · esc decline",
    ] {
        assert!(flat.contains(needle), "{needle} missing:\n{text}");
    }
}

#[test]
fn opening_takes_o_after_a_quiet_second_and_nothing_typed_gets_there() {
    let start = Instant::now();
    let soon = start + QUIET / 2;
    // Typing: however long it goes on, no key in it answers.
    let (mut overlay, urls) = prompt(LINK, start);
    let mut now = start;
    for _ in 0..20 {
        for key in [
            PhysicalKey::O,
            PhysicalKey::Enter,
            PhysicalKey::N,
            PhysicalKey::Tab,
            PhysicalKey::Y,
        ] {
            now += QUIET / 2;
            assert_eq!(overlay.key_at(&press(key), now), OverlayCommand::Stay);
        }
    }
    // A pause, then any key but a bare o: still nothing opens.
    for key in [
        press(PhysicalKey::Y),
        press(PhysicalKey::Tab),
        press(PhysicalKey::Space),
        press_mods(PhysicalKey::O, ModSet::CTRL),
    ] {
        now += QUIET;
        assert_eq!(overlay.key_at(&key, now), OverlayCommand::Stay);
    }
    // A paste counts as typing.
    overlay.handle_paste("o");
    assert!(urls.borrow().answers.is_empty());

    overlay.quiet.set(Some(now));
    now += QUIET;
    let locked = press_mods(PhysicalKey::O, ModSet::NUM_LOCK);
    assert_eq!(overlay.key_at(&locked, now), OverlayCommand::Dismiss);
    drop(overlay);
    assert_eq!(answers(&urls), [Some(LINK.to_owned())], "answered once");

    // Enter declines; Esc declines at once.
    for (key, at) in [
        (PhysicalKey::Enter, start + QUIET),
        (PhysicalKey::Escape, soon),
    ] {
        let (mut overlay, urls) = prompt(LINK, start);
        assert_eq!(overlay.key_at(&press(key), at), OverlayCommand::Dismiss);
        assert_eq!(answers(&urls), [None]);
    }
}

#[test]
fn unanswered_it_expires_and_a_dropped_prompt_declines() {
    let start = Instant::now();
    let (mut overlay, urls) = prompt(LINK, start);
    let late = start + DEADLINE;
    overlay.key_at(&press(PhysicalKey::O), late);
    assert_eq!(answers(&urls), [None], "too late to open");

    let mut stack = crate::render::overlay::OverlayState::new();
    let (mut overlay, urls) = prompt(LINK, start);
    assert!(!overlay.expired());
    overlay.expires = start;
    stack.push(Box::new(overlay));
    assert!(stack.dismiss_expired());
    assert!(!stack.is_active());
    assert_eq!(answers(&urls), [None]);
}

#[test]
fn one_prompt_at_a_time_a_pause_after_a_decline_and_bad_links_are_declined_unasked() {
    let now = Instant::now();
    let ask = |urls: &SharedOpenUrls, url: &str, at| {
        urls.borrow_mut().on_request(&pane(), 3, url, at).is_some()
    };
    for bad in ["file:///etc/passwd", "https://a@evil.example/", "x"] {
        let urls = SharedOpenUrls::default();
        assert!(!ask(&urls, bad, now));
        assert_eq!(answers(&urls), [None]);
    }
    let (mut overlay, urls) = prompt(LINK, now);
    assert!(!ask(&urls, LINK, now), "another is up");
    assert_eq!(answers(&urls), [None]);
    overlay.key_at(&press(PhysicalKey::Escape), now);
    assert_eq!(answers(&urls), [None]);
    assert!(!ask(&urls, LINK, now + COOLDOWN / 2));
    assert!(ask(&urls, LINK, now + COOLDOWN));
}

/// A link longer than the screen scrolls to its end, and a screen too small
/// to show the site cannot open it.
#[test]
fn a_long_link_scrolls_and_an_unreadable_site_cannot_be_opened() {
    let start = Instant::now();
    let url = format!("https://id.example/{}END", "x".repeat(6990));
    let (mut overlay, _urls) = prompt(&url, start);
    let top = rendered(&overlay, 80, 24);
    assert!(top.contains("id.example") && !top.contains("END"), "{top}");
    for _ in 0..500 {
        overlay.key_at(&press(PhysicalKey::PageDown), start);
    }
    let end = rendered(&overlay, 80, 24);
    assert!(end.contains("END"), "{end}");

    let (mut overlay, urls) = prompt(LINK, start);
    rendered(&overlay, 20, 4);
    overlay.key_at(&press(PhysicalKey::O), start + QUIET);
    assert!(answers(&urls).is_empty());
}

#[test]
fn a_link_to_this_machine_forwards_its_port_when_opened() -> Result<(), &'static str> {
    for (url, port) in [
        ("http://localhost:5173/", Some(5173)),
        ("http://app.localhost:3000/", Some(3000)),
        (LINK, Some(8085)),
        ("https://phux.sh/", None),
    ] {
        let (mut overlay, urls) = prompt(url, Instant::now());
        let text = rendered(&overlay, 80, 24);
        let flat: String = text.split(['│', '\n']).map(str::trim).collect();
        assert_eq!(
            flat.contains("forwards that port from mini first"),
            port.is_some(),
            "{text}"
        );
        overlay.key_at(&press(PhysicalKey::O), Instant::now() + QUIET);
        let answer = urls.borrow_mut().take_answers().pop().ok_or("answered")?;
        let expected = port.map(|port| Forward {
            port,
            remote: "mini".to_owned(),
        });
        assert_eq!(answer.forward, expected, "{url}");
    }
    Ok(())
}

/// A machine policy that turns forwarding off here wins: the prompt says
/// so and opening forwards nothing.
#[test]
fn a_policy_that_turns_forwarding_off_forwards_nothing() -> Result<(), &'static str> {
    let link = WebLink::parse("http://localhost:5173/")?;
    let refusal = "forwarding is turned off by the machine policy on this machine".to_owned();
    let (note, forward) = forward_note(&link, "mini", Some(refusal)).ok_or("a note")?;
    assert_eq!(forward, None);
    assert_eq!(
        note[1],
        "Not forwarded: forwarding is turned off by the machine policy on this machine"
    );
    Ok(())
}

/// Declined, nothing is forwarded.
#[test]
fn a_declined_link_forwards_nothing() {
    let (mut overlay, urls) = prompt("http://localhost:5173/", Instant::now());
    overlay.key_at(&press(PhysicalKey::Escape), Instant::now());
    let answer = urls.borrow_mut().take_answers().pop();
    assert!(answer.is_some_and(|answer| answer.link.is_none() && answer.forward.is_none()));
}

/// A forwarded loopback link opens where the forward listens; a sign-in's
/// own link opens as it is.
#[test]
fn a_forwarded_link_opens_where_the_forward_listens() -> Result<(), &'static str> {
    let forward = Forward {
        port: 5173,
        remote: "mini".to_owned(),
    };
    let opened = |url: &str| -> Result<String, &'static str> {
        Ok(forwarded_link(WebLink::parse(url)?, Some(&forward))
            .as_str()
            .to_owned())
    };
    assert_eq!(
        opened("http://0.0.0.0:5173/app")?,
        "http://localhost:5173/app"
    );
    assert_eq!(opened(LINK)?, LINK);
    assert_eq!(
        forwarded_link(WebLink::parse("http://0.0.0.0:5173/")?, None).as_str(),
        "http://0.0.0.0:5173/"
    );
    Ok(())
}

/// Debian's `/bin/sh` is dash, which gives a background job no stdin of its
/// own; macOS has it beside its own.
#[test]
fn a_forward_runs_until_its_client_ends_whichever_shell_it_is_run_by() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let phux = dir.path().join("phux");
    std::fs::write(&phux, "echo listening\nexec sleep 30\n")?;
    for shell in ["/bin/sh", "/bin/dash"] {
        if !std::path::Path::new(shell).exists() {
            continue;
        }
        // The stand-in needs no execute bit: `$0` is run by the same shell.
        let script = FORWARD_SCRIPT.replacen("\"$0\"", &format!("{shell} \"$0\""), 1);
        let mut child = Command::new(shell)
            .args(["-c", &script])
            .arg(&phux)
            .args(["5173", "mini"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut line = String::new();
        if let Some(stdout) = child.stdout.take() {
            std::io::BufRead::read_line(&mut std::io::BufReader::new(stdout), &mut line)?;
        }
        std::thread::sleep(Duration::from_millis(500));
        let early = child.try_wait()?;
        drop(child.stdin.take());
        let by = Instant::now() + Duration::from_secs(10);
        while child.try_wait()?.is_none() && Instant::now() < by {
            std::thread::sleep(Duration::from_millis(20));
        }
        let ended = child.try_wait()?.is_some();
        if !ended {
            child.kill()?;
        }
        assert_eq!(early, None, "{shell} ended it at once");
        assert_eq!(line, "listening\n", "{shell}");
        assert!(ended, "{shell} left it running");
    }
    Ok(())
}
