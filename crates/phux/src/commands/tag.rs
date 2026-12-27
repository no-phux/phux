//! `phux tag` — read and write a Terminal's L3 tags (`phux.tags/v1`,
//! ADR-0027), which the `#tag` selector addresses. The round trips live in
//! [`phux_client::tags`].

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn satellite_tag_output_uses_canonical_selector() {
        let rows = [
            (
                ResourceId::satellite("region/@build", 7),
                vec!["ci".to_owned(), "urgent".to_owned()],
            ),
            (ResourceId::local(3), Vec::new()),
        ];
        assert_eq!(
            tags_table(&rows).lines(),
            [
                "PANE              TAGS",
                "region/@build/@7  ci urgent",
                "@3",
            ]
        );
    }

    #[test]
    fn tags_document_pins_the_shape() {
        let rows = vec![
            (
                ResourceId::local(7),
                vec!["build".to_owned(), "ci".to_owned()],
            ),
            (ResourceId::satellite("edge", 3), Vec::new()),
        ];
        let doc = phux_client::tags::tag_document(Performed::Add, &rows);
        assert_eq!(doc["schema_version"], 1);
        assert_eq!(doc["action"], "add");
        assert_eq!(doc["terminals"].as_array().map(Vec::len), Some(2));
        let (first, second) = (&doc["terminals"][0], &doc["terminals"][1]);
        assert_eq!(first["terminal"], "@7");
        assert_eq!(first["tags"][0], "build");
        assert_eq!(first["tags"][1], "ci");
        assert_eq!(second["terminal"], "edge/@3");
        assert_eq!(
            second["tags"].as_array().map(Vec::len),
            Some(0),
            "an untagged Terminal is an empty list, never an absent key"
        );
        // Exactly these top-level keys, so additive growth is deliberate.
        assert_eq!(doc.as_object().map(serde_json::Map::len), Some(3));
    }
}
