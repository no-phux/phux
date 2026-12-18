//! The window's ground: what the sidebar, the title band and the gutters
//! between panes sit on. Flat is the theme's own colour; a gradient or a
//! picture of the person's choosing shows through the sidebar instead.
//! Pane cards and the terminal grid are never part of it.

use std::path::{Path, PathBuf};

use phux_config_core::rune::GroundStyle;
use rune::Tx;

use crate::desk::{Desk, NoticeKind};

/// What the window's ground draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Ground {
    /// The theme's ground colour, edge to edge.
    #[default]
    Flat,
    /// The theme's ground warmed toward its accent across the window.
    Gradient,
    /// A picture, under a veil of the theme's ground so the chrome reads.
    Image,
}

impl Ground {
    /// Every ground, in the order Settings lists them.
    pub const ALL: [Self; 3] = [Self::Flat, Self::Gradient, Self::Image];

    /// The id a ground is saved and picked by.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Gradient => "gradient",
            Self::Image => "image",
        }
    }

    /// The ground `id` names; Flat for one this build doesn't know.
    pub fn from_id(id: &str) -> Self {
        (Self::ALL.into_iter())
            .find(|ground| ground.id() == id)
            .unwrap_or_default()
    }

    /// What Settings calls it.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Flat => "Flat",
            Self::Gradient => "Gradient",
            Self::Image => "Image",
        }
    }
}

impl From<GroundStyle> for Ground {
    fn from(style: GroundStyle) -> Self {
        match style {
            GroundStyle::Flat => Self::Flat,
            GroundStyle::Gradient => Self::Gradient,
            GroundStyle::Image => Self::Image,
        }
    }
}

impl From<Ground> for GroundStyle {
    fn from(ground: Ground) -> Self {
        match ground {
            Ground::Flat => Self::Flat,
            Ground::Gradient => Self::Gradient,
            Ground::Image => Self::Image,
        }
    }
}

/// `config.toml`'s picture path as the window opens it: `~/` is home.
pub(super) fn picture_path(written: &str) -> String {
    let home = written
        .strip_prefix("~/")
        .and_then(|rest| Some(std::env::home_dir()?.join(rest)));
    home.as_deref()
        .and_then(Path::to_str)
        .map_or_else(|| written.to_owned(), str::to_owned)
}

/// The Image ground's picture: a handle that paints nothing until its
/// worker has decoded it.
#[derive(Default)]
pub(crate) struct Art(pub(crate) Option<rune::Image>);

impl std::fmt::Debug for Art {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "Art(held)"
        } else {
            "Art(none)"
        })
    }
}

/// The pictures the file dialog offers: what the window can decode.
const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];

impl Desk {
    /// Pick the ground. Image draws flat until a picture is chosen.
    pub fn set_ground(&mut self, ground: Ground) {
        if self.file_managed(self.file.ground.is_some()) {
            return;
        }
        self.settings.ground = ground;
        let _ = self.prefs.set("ground", &ground.id());
        self.load_ground_art();
    }

    /// Ask for the picture the Image ground draws, and make it the ground.
    /// The dialog opens where the last picture came from.
    pub fn choose_ground_image(&mut self, tx: &mut Tx) {
        if self.file_managed(self.file.ground_image.is_some()) {
            return;
        }
        let last = Path::new(&self.settings.ground_image).parent();
        let options = rune::FileDialogOptions {
            title: "Choose a background picture".to_owned(),
            directory: last.filter(|dir| dir.is_dir()).map(Path::to_path_buf),
            filters: vec![("Pictures".to_owned(), PICTURES.map(str::to_owned).to_vec())],
            ..rune::FileDialogOptions::default()
        };
        tx.open_file(options, |d: &mut Self, picked, _| {
            if let Ok(Some(path)) = picked {
                d.use_ground_image(&path);
            }
        });
    }

    /// Make the picture at `path` the ground.
    pub(crate) fn use_ground_image(&mut self, path: &Path) {
        let Some(path) = path.to_str() else {
            return self.say(
                NoticeKind::Error,
                "That picture's path isn't text phux can remember.",
            );
        };
        path.clone_into(&mut self.settings.ground_image);
        let _ = self.prefs.set("ground_image", &self.settings.ground_image);
        self.settings_ui.ground_art.0 = None;
        self.set_ground(Ground::Image);
    }

    /// Start decoding the Image ground's picture, once the window has a
    /// cache to decode into. A picture already held is kept.
    pub(crate) fn load_ground_art(&mut self) {
        if self.settings.ground != Ground::Image {
            self.settings_ui.ground_art.0 = None;
            return;
        }
        if self.settings_ui.ground_art.0.is_some() || self.settings.ground_image.is_empty() {
            return;
        }
        let path = PathBuf::from(&self.settings.ground_image);
        self.settings_ui.ground_art.0 =
            (self.connection.resources.images.as_ref()).map(|cache| cache.file(path, 0.0, 1.0));
    }

    /// The ground to draw now. The picture stands in only once it is
    /// decoded; until then, and when its file is gone, the ground is flat.
    pub(crate) fn ground(&self) -> Ground {
        match self.settings.ground {
            Ground::Image if self.ground_picture().is_none() => Ground::Flat,
            ground => ground,
        }
    }

    /// The decoded picture and its size in pixels.
    pub(crate) fn ground_picture(&self) -> Option<(&rune::Image, [u32; 2])> {
        let image = self.settings_ui.ground_art.0.as_ref()?;
        let size = image.size().filter(|[w, h]| *w > 0 && *h > 0)?;
        Some((image, size))
    }

    /// What Settings' Ground row shows: the picture's file name beside Image.
    pub fn ground_label(&self) -> String {
        let ground = self.settings.ground;
        let name = Path::new(&self.settings.ground_image).file_name();
        match (ground, name.and_then(|name| name.to_str())) {
            (Ground::Image, Some(name)) => format!("Image · {name}"),
            _ => ground.title().to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ground_is_remembered_by_its_id() {
        for ground in Ground::ALL {
            assert_eq!(Ground::from_id(ground.id()), ground);
        }
        assert_eq!(Ground::from_id("plasma"), Ground::Flat, "an unknown id");
    }

    #[test]
    fn a_picture_that_never_decodes_leaves_the_ground_flat() {
        let mut desk = crate::test_support::settings_window();
        desk.settings.ground = Ground::Image;
        desk.settings.ground_image = "/nonexistent/phux/picture.png".to_owned();
        desk.load_ground_art();
        assert_eq!(desk.ground(), Ground::Flat);
        assert_eq!(desk.ground_label(), "Image · picture.png");
        desk.settings.ground = Ground::Gradient;
        desk.load_ground_art();
        assert_eq!(desk.ground(), Ground::Gradient);
        assert!(
            desk.settings_ui.ground_art.0.is_none(),
            "a picture not shown is let go"
        );
    }
}

#[cfg(test)]
mod file_tests {
    use super::*;
    use phux_config_core::rune::RuneCfg;

    #[test]
    fn the_file_names_the_ground_and_its_picture() {
        let file = RuneCfg {
            ground: Some(GroundStyle::Gradient),
            ground_image: Some("/pictures/dusk.png".into()),
            ..RuneCfg::default()
        };
        let settings = crate::desk::settings::Settings::load(&rune::prefs::Prefs::memory());
        let settings = settings.over(&file);
        assert_eq!(settings.ground, Ground::Gradient);
        assert_eq!(settings.ground_image, "/pictures/dusk.png");
        assert!(!picture_path("~/dusk.png").starts_with('~'));
    }
}
