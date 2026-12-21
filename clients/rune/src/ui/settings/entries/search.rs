use super::{Category, Desk, Entry, keyboard, lab_detail, on_off};

impl Entry {
    pub(super) fn matches(
        self,
        desk: &Desk,
        category: Category,
        query: &str,
        scratch: &mut String,
    ) -> bool {
        let (title, detail, shown, value, aliases) = match self {
            Self::Fixed(spec, _) => (
                spec.title,
                (spec.detail)(desk),
                spec.shown_detail(desk),
                spec.value(desk),
                spec.aliases,
            ),
            Self::Lab(lab) => (
                lab.title,
                lab_detail(lab, desk),
                "",
                desk.lab_choice(lab)
                    .map_or_else(|| "Default".to_owned(), on_off),
                "labs feature flag experimental preview",
            ),
            Self::Key(action) => {
                let (title, detail, value, aliases) = keyboard::searched(action, desk);
                (title, detail, "", value, aliases)
            }
        };
        let category = category.name();
        // Reuse one buffer across the whole list, including all shortcut rows.
        scratch.clear();
        for field in [title, detail, shown, category, &value, aliases] {
            scratch.push_str(field);
            scratch.push(' ');
        }
        if scratch.is_ascii() {
            scratch.make_ascii_lowercase();
        } else {
            *scratch = scratch.to_lowercase();
        }
        query.split_whitespace().all(|word| scratch.contains(word))
    }
}
