//! Real PNG workers and GPU readback while a wire producer keeps publishing.
use super::*;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc,
};
use std::time::Duration;

mod kept;
mod retirement;

fn crc(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

fn png(marker: u32) -> Vec<u8> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    // Nontrivial screenshot dimensions, real encoding and mip generation.
    let (w, h) = (1024, 576);
    let pixels: Vec<_> = (0..w * h)
        .flat_map(|i| {
            if i / w < h / 8 {
                [marker.to_le_bytes()[0], 255, marker.to_le_bytes()[1], 255]
            } else if i % w < w / 2 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        })
        .collect();
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target-rune")
        .join(format!(
            "stream-fixture-{}-{}.png",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    rune::render::write_png(&path, w, h, &pixels).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    bytes
}

fn stamped(base: &[u8], seq: u64) -> Vec<u8> {
    // A valid, unique PNG tEXt chunk defeats content-cache deduplication.
    // Every update really would queue a fresh decoder job in the old path.
    let mut chunk = b"tEXtframe\0".to_vec();
    chunk.extend_from_slice(seq.to_string().as_bytes());
    let mut bytes = base[..base.len() - 12].to_vec();
    bytes.extend_from_slice(&u32::try_from(chunk.len() - 4).unwrap().to_be_bytes());
    bytes.extend_from_slice(&chunk);
    bytes.extend_from_slice(&crc(&chunk).to_be_bytes());
    bytes.extend_from_slice(&base[base.len() - 12..]);
    bytes
}

fn live() -> (
    Arc<Client>,
    Runtime<Desk>,
    mpsc::Receiver<()>,
    Arc<AtomicUsize>,
) {
    let (client, mut rt) = fixture(
        &[record(1, ResourceKind::PixelSurface)],
        &doc(LayoutNode::Leaf(id(1))),
    );
    let (tx, rx) = mpsc::channel();
    let completed = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&completed);
    rt.state.connection.resources.images = Some(rune::ImageCache::new(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        let _ = tx.send(());
    })));
    (client, rt, rx, completed)
}

fn update(client: &Client, seq: u64, bytes: &[u8]) {
    update_on(client, StreamId::new(1).unwrap(), seq, bytes);
}

fn update_on(client: &Client, stream_id: StreamId, seq: u64, bytes: &[u8]) {
    client
        .feed(FrameKind::ResourceOutput {
            terminal_id: id(1),
            stream_id,
            bootstrap_id: BootstrapId::new(1).unwrap(),
            seq,
            bytes: bytes.to_vec().into(),
        })
        .unwrap();
}

fn ready(rt: &Runtime<Desk>) -> Option<rune::ImageId> {
    let document = &rt.state.connection.resources.entries[&id(1)];
    match &document.body {
        // A first image is exposed while decoding. Its worker may finish
        // after step() built the scene; wait for application promotion so
        // the scene, not just the live handle, has its uploadable pixels.
        Body::Surface(image)
            if image.size().is_some()
                && image.error().is_none()
                && document
                    .surface
                    .flight
                    .as_ref()
                    .is_none_or(|job| job.image.id() != image.id()) =>
        {
            Some(image.id())
        }
        _ => None,
    }
}

fn finish(rt: &mut Runtime<Desk>, wake: &mpsc::Receiver<()>) {
    wake.recv_timeout(Duration::from_secs(10))
        .expect("real decoder completion, not a timing sleep");
    rt.update(|d, _| {
        d.finish_document_images();
    });
    rt.frame(1.0);
    rt.frame(1.0);
}

fn render(rt: &mut Runtime<Desk>, renderer: &mut rune::render::Renderer) -> Vec<u8> {
    crate::ui::offscreen(crate::test_support::gpu(), renderer, rt, (800, 600))
}

fn marker(rt: &Runtime<Desk>, pixels: &[u8]) -> [u8; 4] {
    // The band's mean colour: Rune's scaled sampling spreads the band over
    // a few shades (more on Linux's software GPU), and batches sit 40 apart.
    let band: Vec<_> = (pixels.as_chunks::<4>().0.iter())
        .filter(|p| p[1] > 240)
        .collect();
    assert!(
        band.len() > 1000,
        "producer marker was actually GPU-rendered: {} of {} pixels; draws (page, rect, clip) {:?}; atlas (id, active, shown, dirty) {:?}",
        band.len(),
        pixels.len() / 4,
        image_draws(rt)
            .map(|i| (i.params[0], i.rect, i.clip))
            .collect::<Vec<_>>(),
        rt.images
            .pages
            .iter()
            .map(|p| (p.page_id(), p.is_active(), p.is_shown(), p.dirty))
            .collect::<Vec<_>>()
    );
    let mean = |channel: usize| {
        let sum: usize = band.iter().map(|p| usize::from(p[channel])).sum();
        u8::try_from(sum / band.len()).unwrap_or(u8::MAX)
    };
    [mean(0), 255, mean(2), 255]
}

/// A producer thread publishing 64 unique PNGs a batch, each batch a new
/// colour; it sends each batch's last seq and waits for a go-ahead.
fn spawn_producer(
    client: &Arc<Client>,
) -> (
    std::thread::JoinHandle<()>,
    mpsc::Receiver<u64>,
    mpsc::SyncSender<()>,
) {
    let (batch_tx, batch_rx) = mpsc::sync_channel(1);
    let (next_tx, next_rx) = mpsc::sync_channel(1);
    let producer_client = Arc::clone(client);
    let producer = std::thread::spawn(move || {
        for batch in 1..=512 {
            // Far apart in colour: the render pipeline rounds markers one
            // step apart to the same pixel, so adjacent batches looked alike.
            let base = png(u32::try_from(batch).unwrap() * 40 % 256);
            for seq in ((batch - 1) * 64 + 1)..=(batch * 64) {
                update(&producer_client, seq, &stamped(&base, seq));
            }
            if batch_tx.send(batch * 64).is_err()
                || next_rx.recv_timeout(Duration::from_secs(10)).is_err()
            {
                break;
            }
        }
    });
    (producer, batch_rx, next_tx)
}

/// What the bursts drew: each distinct image, its GPU marker colour, and
/// the last seq published.
#[derive(Default)]
struct Drawn {
    images: Vec<rune::ImageId>,
    markers: Vec<[u8; 4]>,
    published: u64,
}

/// A large still can have decoded pixels but no draw until Rune's upload
/// worker publishes its texture. Cache wakes also cover unrelated decodes.
fn await_upload(rt: &Runtime<Desk>, wake: &mpsc::Receiver<()>) {
    let Some(device) = rt.images.gpu_device_key() else {
        return; // The first paint has not registered an uploader yet.
    };
    if image_draws(rt).next().is_some() {
        return;
    }
    let Body::Surface(image) = &rt.state.connection.resources.entries[&id(1)].body else {
        panic!("the promoted surface disappeared");
    };
    let start = Instant::now();
    while !image.is_resident_on(device) {
        let remaining = Duration::from_secs(10).saturating_sub(start.elapsed());
        wake.recv_timeout(remaining)
            .expect("the promoted image must reach the active GPU");
    }
}

/// Paint `image` and check the producer's marker really reached the GPU.
fn draw(
    rt: &mut Runtime<Desk>,
    renderer: &mut rune::render::Renderer,
    drawn: &mut Drawn,
    image: rune::ImageId,
    wake: &mpsc::Receiver<()>,
) {
    await_upload(rt, wake);
    // Rune hands a new image's pixels to the GPU on a ring without waiting
    // (rune#6571), so the first paint may still draw the last texture.
    let _ = render(rt, renderer);
    rt.frame(1.0);
    let pixels = render(rt, renderer);
    drawn.markers.push(marker(rt, &pixels));
    let rgba = pixels.as_chunks::<4>().0;
    for channel in [0, 2] {
        let count = rgba
            .iter()
            .filter(|p| p[channel] > 220 && p[1] < 40)
            .count();
        assert!(count > 1000, "channel {channel}: {count} solid pixels");
    }
    drawn.images.push(image);
}

/// Step through the bursts, drawing every new complete image, until three.
fn draw_bursts(
    rt: &mut Runtime<Desk>,
    wake: &mpsc::Receiver<()>,
    completed: &AtomicUsize,
    batch_rx: &mpsc::Receiver<u64>,
    next_tx: &mpsc::SyncSender<()>,
) -> Drawn {
    let gpu = crate::test_support::gpu();
    let mut renderer = rune::render::Renderer::new(&gpu.device, rune::render::OFFSCREEN_FORMAT);
    let mut drawn = Drawn::default();
    for _ in 0..512 {
        drawn.published = batch_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        // Continue publishing before and during rendering; there is no
        // stop-the-producer / wait-for-the-last-static-frame acceptance step.
        step(rt);
        next_tx.send(()).unwrap();
        if let Some(image) = ready(rt)
            && drawn.images.last() != Some(&image)
        {
            draw(rt, &mut renderer, &mut drawn, image, wake);
        }
        let d = &rt.state.connection.resources.entries[&id(1)];
        assert!(
            d.surface.started <= completed.load(Ordering::SeqCst) + 1,
            "at most one queued/running decode"
        );
        assert!(
            d.surface.started < usize::try_from(drawn.published).unwrap(),
            "bursts coalesce rather than queue every PNG"
        );
        if drawn.images.len() >= 3 {
            break;
        }
        // Observe the worker through its actual completion signal, while the
        // bounded producer is still publishing the next burst.
        if ready(rt).is_none() {
            wake.recv_timeout(Duration::from_secs(10)).unwrap();
        }
    }
    drawn
}

/// Drain to the latest cut, then verify the cache really ran only the
/// bounded set of submitted decoder jobs.
fn assert_drained(rt: &mut Runtime<Desk>, wake: &mpsc::Receiver<()>, completed: &AtomicUsize) {
    step(rt);
    while rt.state.connection.resources.entries[&id(1)]
        .surface
        .flight
        .is_some()
    {
        finish(rt, wake);
    }
    let surface = &rt.state.connection.resources.entries[&id(1)].surface;
    // Every job woke the window when it finished; Rune may wake it again
    // as the pixels reach the GPU, so wakes can outnumber jobs.
    assert!(surface.started <= completed.load(Ordering::SeqCst));
    assert!(surface.pending.is_none());
}

#[test]
fn sustained_unique_png_wire_bursts_render_first_and_subsequent_complete_frames() {
    let base = png(0);
    let (client, mut rt, wake, completed) = live();
    publish(&client, 1, ResourceKind::PixelSurface, &stamped(&base, 0));
    step(&mut rt);
    let first = rt.state.connection.resources.entries[&id(1)]
        .surface
        .flight
        .as_ref()
        .unwrap()
        .image
        .id();
    let (producer, batch_rx, next_tx) = spawn_producer(&client);
    let drawn = draw_bursts(&mut rt, &wake, &completed, &batch_rx, &next_tx);
    drop(next_tx);
    drop(batch_rx);
    producer.join().unwrap();
    let Drawn {
        images,
        markers,
        published,
    } = drawn;
    assert_eq!(
        images.first(),
        Some(&first),
        "the first in-flight image is not abandoned"
    );
    assert!(
        images.len() >= 3,
        "sustained input must render subsequent complete images too"
    );
    assert!(published >= 192);
    assert!(
        markers.iter().any(|color| *color != markers[0]),
        "GPU pixels, not just image handles, advance with the ongoing producer: {markers:?} published {published}"
    );
    // Drain after proving live progress.
    assert_drained(&mut rt, &wake, &completed);
    report(published, images.len(), completed.load(Ordering::SeqCst));
}

#[expect(clippy::print_stderr, reason = "the acceptance run's evidence line")]
fn report(published: u64, images: usize, jobs: usize) {
    eprintln!(
        "live PNG acceptance: {published}+ unique wire updates, {images} distinct GPU-rendered images, {jobs} real decoder jobs"
    );
}

#[test]
fn invalid_or_empty_new_png_clears_old_pixels_and_cannot_be_overwritten_by_an_old_decode() {
    let (client, mut rt, wake, _) = live();
    publish(&client, 1, ResourceKind::PixelSurface, PNG);
    step(&mut rt);
    finish(&mut rt, &wake);
    let old = ready(&rt).unwrap();
    update(&client, 1, &stamped(PNG, 1));
    step(&mut rt);
    assert_eq!(
        ready(&rt),
        Some(old),
        "last good pixels stay while a valid next frame decodes"
    );
    update(&client, 2, b"not PNG");
    step(&mut rt);
    assert!(
        matches!(&rt.state.connection.resources.entries[&id(1)].body, Body::Invalid(error) if error.contains("PNG"))
    );
    finish(&mut rt, &wake);
    assert!(
        ready(&rt).is_none(),
        "obsolete completion never resurrects stale pixels"
    );
    update(&client, 3, &PNG[..24]); // signature is valid; actual decoder must reject it.
    step(&mut rt);
    finish(&mut rt, &wake);
    assert!(
        matches!(&rt.state.connection.resources.entries[&id(1)].body, Body::Invalid(error) if error.contains("PNG"))
    );
    assert!(image_draws(&rt).next().is_none());
    update(&client, 4, PNG);
    step(&mut rt);
    finish(&mut rt, &wake);
    assert!(ready(&rt).is_some(), "a later valid cut recovers");
    update(&client, 5, b"");
    step(&mut rt);
    assert!(matches!(
        rt.state.connection.resources.entries[&id(1)].body,
        Body::Empty
    ));
}

fn observe(rt: &mut Runtime<Desk>, client: &Client) {
    let observation = client.take_activity();
    rt.update(|d, tx| {
        d.observe(client, observation, tx);
    });
}

#[test]
fn malformed_latest_png_queued_behind_a_valid_decode_replaces_last_good_pixels_with_error() {
    let (client, mut rt, wake, _) = live();
    publish(&client, 1, ResourceKind::PixelSurface, PNG);
    step(&mut rt);
    finish(&mut rt, &wake);
    update(&client, 1, &stamped(PNG, 1));
    observe(&mut rt, &client);
    update(&client, 2, &PNG[..24]);
    observe(&mut rt, &client);
    assert_eq!(
        rt.state.connection.resources.entries[&id(1)]
            .surface
            .pending
            .as_deref(),
        Some(&PNG[..24])
    );
    finish(&mut rt, &wake); // valid flight completes; malformed latest starts.
    assert!(ready(&rt).is_some());
    finish(&mut rt, &wake); // real decoder reports malformed PNG, not stale success.
    assert!(
        matches!(&rt.state.connection.resources.entries[&id(1)].body, Body::Invalid(error) if error.contains("PNG"))
    );
    assert!(image_draws(&rt).next().is_none());
}

fn replace_record(client: &Client, record: ResourceRecord) {
    let request_id = client
        .with_control(ControlPlane::refresh_organization)
        .unwrap();
    let page = OrganizationPage::new(AuthorityId::new([1; 16]).unwrap(), Revision::new(2), 0)
        .with_sessions(vec![
            SessionRecord::new(session(), "work", Revision::new(1))
                .with_arrangement(Some(arrangement()))
                .with_live(Some(SessionId::new(1))),
        ])
        .with_resources(vec![record]);
    crate::wire_fixture::answer(
        client,
        request_id,
        CommandValue::OrganizationPage(Box::new(page)),
    );
}

#[test]
fn resource_identity_teardown_drops_latest_png_and_ignores_old_worker_completion() {
    for change in ["key", "activation", "epoch", "removed"] {
        let (client, mut rt, wake, completed) = live();
        publish(&client, 1, ResourceKind::PixelSurface, PNG);
        observe(&mut rt, &client);
        update(&client, 1, &stamped(PNG, 1));
        observe(&mut rt, &client);
        assert!(
            rt.state.connection.resources.entries[&id(1)]
                .surface
                .pending
                .is_some()
        );
        match change {
            "key" => replace_record(
                &client,
                record(2, ResourceKind::PixelSurface).with_live(Some(id(1))),
            ),
            "activation" => replace_record(
                &client,
                record(1, ResourceKind::PixelSurface).with_activation(Some(
                    phux_protocol::wire::frame::ActivationInfo::new(
                        phux_protocol::ids::ActivationId::new(1),
                        phux_protocol::ids::ServerInstance::new([2; 16]),
                        phux_protocol::wire::frame::ExecState::Running,
                    ),
                )),
            ),
            "epoch" => client.with_control(ControlPlane::connection_opened),
            _ => remove(&client, 1, ResourceKind::PixelSurface),
        }
        observe(&mut rt, &client);
        finish(&mut rt, &wake); // the dropped document's real cache job completes.
        assert_eq!(
            completed.load(Ordering::SeqCst),
            1,
            "pending PNG was never submitted after teardown"
        );
        if let Some(document) = rt.state.connection.resources.entries.get(&id(1)) {
            assert!(matches!(document.body, Body::Pending));
            assert!(document.surface.flight.is_none());
            assert!(document.surface.pending.is_none());
            assert_eq!(document.surface.started, 0);
        }
    }
}
