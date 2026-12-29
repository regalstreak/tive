//! What can be taken out of a block and dropped on another one or, on a Mac, on another app:
//! files, pictures of a chat, and the code in it.

use std::path::{Path, PathBuf};

use gpui::{Context, Render, RenderImage, Window, div, prelude::*, px};

use crate::glass::{Glass, Material as _};
use crate::theme::{MONO, Theme};
use crate::ui;

/// A piece of text on its way.
#[derive(Clone)]
pub struct DraggedText {
    pub text: String,
    /// Of code. What was said in words has none.
    pub language: Option<String>,
}

impl DraggedText {
    /// As it goes into a message.
    pub fn quoted(&self) -> String {
        let text = self.text.trim_end();
        match &self.language {
            Some(language) => format!("```{language}\n{text}\n```\n"),
            None => format!("{text}\n"),
        }
    }
}

impl Render for DraggedText {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(window.appearance());
        let first = self.text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default().trim().to_owned();
        let chip = div().max_w(px(320.)).px(px(10.)).h(ui::row(28.)).flex().items_center();
        chip.glass(Glass::Menu, 9., &theme)
            .font_family(MONO)
            .text_size(ui::words(12.))
            .text_color(theme.text)
            .child(div().min_w_0().truncate().child(first))
    }
}

/// Whether a message rather shows it than names it.
pub fn is_picture(path: &Path) -> bool {
    let ending = path.extension().map(|ending| ending.to_string_lossy().to_lowercase());
    matches!(ending.as_deref(), Some("png" | "jpg" | "jpeg" | "gif" | "webp"))
}

/// Where a picture of a chat is a file while it is dragged. The chat and its blob name it.
pub fn place_of(blob: &str, name: &str) -> PathBuf {
    let safe = |text: &str, most: usize| -> String {
        let kept = text.chars().filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '));
        kept.take(most).collect::<String>().trim().to_owned()
    };
    let name = safe(name.rsplit_once('.').map_or(name, |(name, _)| name), 60);
    let name = if name.is_empty() { "Picture".to_owned() } else { name };
    let folder = std::env::temp_dir().join("tive-dragged").join(safe(blob, 90));
    folder.join(format!("{name}.png"))
}

/// Writes it once it is really dragged.
pub fn write(image: &RenderImage, to: &Path) -> Option<()> {
    let size = image.size(0);
    let mut pixels = image.as_bytes(0)?.to_vec();
    // The screen has blue first.
    pixels.chunks_exact_mut(4).for_each(|pixel| pixel.swap(0, 2));
    let picture = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels)?;
    std::fs::create_dir_all(to.parent()?).ok()?;
    picture.save(to).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_quoted_and_words_are_not() {
        let said = |language: Option<&str>| {
            DraggedText { text: "a\nb\n".into(), language: language.map(str::to_owned) }.quoted()
        };
        assert_eq!([said(Some("sh")), said(None)], ["```sh\na\nb\n```\n", "a\nb\n"]);
    }

    #[test]
    fn a_picture_is_a_file_with_its_name_in_a_folder_of_ours() {
        let at = place_of("ab/../c1", "../../Sunset over.sea.png");
        assert!(at.starts_with(std::env::temp_dir().join("tive-dragged")), "{at:?}");
        assert!(at.ends_with("abc1/Sunset oversea.png"), "{at:?}");
        assert!(place_of("x", "").ends_with("x/Picture.png"));
        assert_eq!([is_picture(Path::new("a.PNG")), is_picture(Path::new("a.rs"))], [true, false]);

        let blue = image::Frame::new(image::RgbaImage::from_pixel(2, 1, image::Rgba([255, 0, 0, 255])));
        let to = std::env::temp_dir().join(format!("tive-dragged-{}", std::process::id())).join("a.png");
        write(&RenderImage::new(vec![blue]), &to).unwrap();
        assert_eq!(image::open(&to).unwrap().to_rgba8().get_pixel(0, 0).0, [0, 0, 255, 255]);
        std::fs::remove_dir_all(to.parent().unwrap()).unwrap();
    }
}
