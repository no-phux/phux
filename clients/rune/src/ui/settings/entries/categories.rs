//! Category summaries and the visible rows for a category or a search.

use super::{
    Category, DEVELOPER_MODE, Desk, Entry, HOSTS, LABS, NOT_YET, NOTIFICATIONS, font_size,
    keyboard, theme_name,
};

pub(in crate::ui::settings) fn category_value(category: Category, desk: &Desk) -> String {
    match category {
        Category::Appearance => theme_name(desk),
        Category::Terminal => font_size(desk),
        Category::Keyboard => keyboard::value(desk),
        Category::Notifications if (NOTIFICATIONS.shown)(desk) => NOTIFICATIONS.value(desk),
        Category::Notifications => NOT_YET.to_owned(),
        Category::RemoteHosts => HOSTS.value(desk),
        Category::Developer => DEVELOPER_MODE.value(desk),
        Category::Labs => {
            let on = LABS.iter().filter(|lab| desk.lab_on(lab)).count();
            format!("{on} on")
        }
        Category::About => (desk.native.as_ref())
            .and_then(|native| native.app.clone())
            .unwrap_or_else(|| crate::updates::VERSION.to_owned()),
    }
}

pub(in crate::ui::settings) fn matching(desk: &Desk) -> Vec<(Category, Vec<Entry>)> {
    let query = desk.settings_ui.query.text.trim().to_lowercase();
    let chosen = desk.settings_ui.category.unwrap_or(Category::Appearance);
    let mut scratch = String::new();
    Category::shown()
        .filter_map(|category| {
            if query.is_empty() && category != chosen {
                return None;
            }
            let mut entries = Entry::for_category(desk, category);
            if !query.is_empty() {
                entries.retain(|entry| entry.matches(desk, category, &query, &mut scratch));
            }
            (!entries.is_empty()).then_some((category, entries))
        })
        .collect()
}
