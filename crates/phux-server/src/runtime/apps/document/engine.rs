//! The replicated-document engine behind the `AccessibilityTree`,
//! `PixelSurface` and `Document` kinds: one document a producer replaces whole, and viewers
//! that always want the newest (`docs/resource-kinds.md`).
//!
//! The engine keeps the latest document and its sequence. Every publish
//! takes the next sequence and goes out on the output broadcast as one
//! [`ResourceOutput::Live`] message; a viewer that falls behind is recut
//! from the latest document by its pump, so intermediate documents are the
//! only thing a slow viewer ever skips. A [`DocumentKind`] says which
//! resource kind an engine serves and what a valid document is.

#[cfg(test)]
mod tests {
    use super::*;

    async fn publish(handle: &ResourceHandle, bytes: &[u8]) -> Result<Published, PublishRejection> {
        let (reply, rx) = oneshot::channel();
        handle
            .document::<TreeDocument>()
            .unwrap()
            .publish
            .send(PublishRequest {
                bytes: Bytes::copy_from_slice(bytes),
                reply,
            })
            .await
            .unwrap();
        rx.await.unwrap()
    }

    async fn snapshot(handle: &ResourceHandle) -> TreeSnapshot {
        let (reply, rx) = oneshot::channel();
        handle
            .document::<TreeDocument>()
            .unwrap()
            .snapshot
            .send(SnapshotRequest { reply })
            .await
            .unwrap();
        rx.await.unwrap()
    }

    #[test]
    fn the_newest_document_wins_and_a_broken_one_changes_nothing() {
        crate::runtime::test_support::block_on_local(async {
            let token = CancellationToken::new();
            let bundle = DocumentActor::<TreeDocument>::build(
                ResourceId::default(),
                "Safari",
                token.clone(),
            );
            let handle = bundle.handle;
            let mut live = handle.output.subscribe();
            tokio::task::spawn_local(bundle.actor.run());

            assert_eq!(
                snapshot(&handle).await,
                TreeSnapshot {
                    base_seq: 0,
                    document: None
                }
            );
            assert_eq!(
                publish(&handle, b"{\"role\":\"window\"}")
                    .await
                    .map(|p| p.seq),
                Ok(1)
            );
            assert!(matches!(
                publish(&handle, b"{not json").await,
                Err(PublishRejection::Invalid(_))
            ));
            assert_eq!(publish(&handle, b"[1,2]").await.map(|p| p.seq), Ok(2));
            let cut = snapshot(&handle).await;
            assert_eq!(cut.base_seq, 2);
            assert_eq!(cut.document.as_deref(), Some(&b"[1,2]"[..]));
            let ResourceOutput::Live { seq, .. } = live.try_recv().unwrap() else {
                panic!("live output");
            };
            assert_eq!(seq, 1);
            token.cancel();
        });
    }

    #[test]
    fn a_surface_takes_a_png_or_a_jpeg_with_area() {
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend_from_slice(&640u32.to_be_bytes());
        png.extend_from_slice(&480u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        assert_eq!(image_size(&png), Ok((ImageFormat::Png, 640, 480)));
        assert!(SurfaceDocument::validate("", &png).is_ok());
        let jpeg = [0xff, 0xd8, 0xff, 0xc2, 0, 11, 8, 0, 3, 0, 5, 1, 1, 0x11, 0];
        assert!(SurfaceDocument::validate("", &jpeg).is_ok());
        assert!(SurfaceDocument::validate("", b"GIF89a\x05\x00\x03\x00").is_err());
        assert!(SurfaceDocument::validate("", b"{\"not\":\"png\"}").is_err());
        let mut flat = png.clone();
        flat[20..24].copy_from_slice(&0u32.to_be_bytes());
        assert!(SurfaceDocument::validate("", &flat).is_err());
    }

    #[test]
    fn a_typed_document_is_checked_by_its_content_type_family() {
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 1]);
        let check = |content_type: &str, bytes: &[u8]| TypedDocument::validate(content_type, bytes);
        assert!(check("image/png", &png).is_ok());
        assert!(check("image/png", b"not a png").is_err());
        assert!(
            check(
                "image/png",
                &[0xff, 0xd8, 0xff, 0xc0, 0, 11, 8, 0, 1, 0, 1, 1]
            )
            .is_err()
        );
        assert!(check("application/json", b"{\"a\":[1]}").is_ok());
        assert!(check("Application/JSON; charset=utf-8", b"{oops").is_err());
        assert!(check("text/markdown", "# héllo".as_bytes()).is_ok());
        assert!(check("text/csv", b"a,\xff").is_err());
        assert!(check("image/svg+xml", b"\xc3").is_err());
        assert!(check("application/ld+json", b"{}").is_ok());
        assert!(check("image/jpeg", b"\xff\xd8 anything").is_ok());
        assert!(check("application/octet-stream", &[0xff; 16]).is_ok());
        assert!(check("text/plain", &vec![b'a'; MAX_DOCUMENT_BYTES + 1]).is_err());
    }
}
