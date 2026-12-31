use gpui::{Div, canvas, div, prelude::*, px};

// The shared controls use Segoe Fluent codepoints. Draw their equivalents on
// macOS with the inherited foreground, including hover and selection colors.
fn symbol(glyph: &str) -> &'static [u8] {
    macro_rules! path {
        ($d:literal) => {
            concat!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="none" stroke="black" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" d=""#,
                $d,
                r#""/></svg>"#
            ).as_bytes()
        };
    }

    match glyph {
        "\u{e700}" => {
            path!("M4 4H20Q22 4 22 6V18Q22 20 20 20H4Q2 20 2 18V6Q2 4 4 4ZM9 4V20M5 9H6M5 12H6")
        }
        "\u{e70d}" => path!("M4 8L12 16L20 8"),
        "\u{e711}" => path!("M5 5L19 19M19 5L5 19"),
        "\u{e713}" => path!(
            "M10 2H14L15 5L18 6L21 6L23 10L20 12L21 16L19 19L16 18L14 22H10L8 18L5 19L3 16L4 12L1 10L3 6L6 6L9 5ZM16 12A4 4 0 1 0 8 12A4 4 0 1 0 16 12"
        ),
        "\u{e721}" => path!("M17 10A7 7 0 1 1 3 10A7 7 0 1 1 17 10M15 15L22 22"),
        "\u{e72b}" => path!("M20 12H4M11 5L4 12L11 19"),
        "\u{e72e}" => path!("M5 10H19V21H5ZM8 10V7A4 4 0 1 1 16 7V10M12 14V17"),
        "\u{e734}" => path!("M12 2L15 8L22 9L17 14L18 21L12 18L6 21L7 14L2 9L9 8Z"),
        "\u{e73f}" => path!("M3 10H10V3M10 10L3 3M21 14H14V21M14 14L21 21"),
        "\u{e740}" => path!("M14 10L21 3M14 3H21V10M10 14L3 21M3 14V21H10"),
        "\u{e74f}" => path!("M2 9H6L12 4V20L6 15H2ZM16 9L22 15M22 9L16 15"),
        "\u{e767}" => path!("M2 9H6L12 4V20L6 15H2ZM16 8Q20 12 16 16M19 5Q26 12 19 19"),
        "\u{e768}" | "\u{f5b0}" => path!("M6 3L21 12L6 21Z"),
        "\u{e769}" | "\u{f8ae}" => path!("M6 4H9V20H6ZM15 4H18V20H15Z"),
        "\u{e774}" => path!(
            "M22 12A10 10 0 1 1 2 12A10 10 0 1 1 22 12M2 12H22M12 2C6 6 6 18 12 22C18 18 18 6 12 2"
        ),
        "\u{e77b}" => path!("M16 7A4 4 0 1 1 8 7A4 4 0 1 1 16 7M4 21C4 12 20 12 20 21Z"),
        "\u{e783}" => path!("M22 12A10 10 0 1 1 2 12A10 10 0 1 1 22 12M12 7V13M12 17V17.1"),
        "\u{e790}" => path!("M10 4Q10 12 2 13Q10 14 10 22Q11 14 18 13Q11 12 10 4ZM19 2V8M16 5H22"),
        "\u{e7e8}" => path!("M12 2V11M6 5A9 9 0 1 0 18 5"),
        "\u{e892}" => path!("M5 4V20M19 4L6 12L19 20Z"),
        "\u{e893}" => path!("M19 4V20M5 4L18 12L5 20Z"),
        "\u{e895}" => path!("M4 12A8 8 0 0 1 18 7L21 10M21 4V10H15M20 12A8 8 0 0 1 6 17L3 14M3 20V14H9"),
        "\u{e8ac}" => path!("M3 4H21V17H3ZM9 21H15M12 17V21"),
        "\u{e8b1}" => path!(
            "M3 6H6C12 6 12 18 18 18H21M18 15L21 18L18 21M3 18H6Q8 18 10 15M14 9Q16 6 18 6H21M18 3L21 6L18 9"
        ),
        "\u{e8d6}" => path!(
            "M9 18V5L21 3V16M9 18A3.5 2.8 0 1 1 2 18A3.5 2.8 0 1 1 9 18M21 16A3.5 2.8 0 1 1 14 16A3.5 2.8 0 1 1 21 16M9 9L21 7"
        ),
        "\u{e8fd}" => path!("M3 5H5M9 5H21M3 12H5M9 12H21M3 19H5M9 19H21"),
        "\u{e921}" => path!("M3 4H21V20H3ZM7 15H17"),
        "\u{e995}" => path!("M3 10V14M8 5V19M13 2V22M18 7V17M22 10V14"),
        "\u{e9e9}" => path!("M5 3V21M12 3V21M19 3V21M2 15H8M9 8H15M16 16H22"),
        "\u{eb51}" => {
            path!("M12 21L4 13A5 5 0 0 1 11 6L12 7L13 6A5 5 0 0 1 20 13Z")
        }
        "\u{eb52}" => {
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path stroke="black" stroke-width="1.9" stroke-linejoin="round" d="M12 21L4 13A5 5 0 0 1 11 6L12 7L13 6A5 5 0 0 1 20 13Z"/></svg>"#
        }
        "\u{f3b1}" => path!("M11 3H4V21H11M9 12H22M17 7L22 12L17 17"),
        _ => path!("M9 8A3 3 0 1 1 13 11Q12 12 12 14M12 18V19"),
    }
}

pub fn icon(glyph: &'static str, size: f32) -> Div {
    div().size(px(size)).flex_shrink_0().child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let color = window.text_style().color;
                let _ = window.paint_svg(
                    bounds,
                    glyph.into(),
                    Some(symbol(glyph)),
                    Default::default(),
                    color,
                    cx,
                );
            },
        )
        .size_full(),
    )
}

#[cfg(test)]
mod tests {
    use super::symbol;

    #[test]
    fn toolbar_and_player_icons_have_visible_masks_without_segoe() {
        let renderer = gpui::SvgRenderer::new(std::sync::Arc::new(()));
        for glyph in [
            "\u{e700}", "\u{e70d}", "\u{e711}", "\u{e713}", "\u{e721}", "\u{e72b}", "\u{e72e}",
            "\u{e734}", "\u{e73f}", "\u{e740}", "\u{e74f}", "\u{e767}", "\u{e768}", "\u{e769}",
            "\u{e774}", "\u{e77b}", "\u{e790}", "\u{e7e8}", "\u{e892}", "\u{e893}", "\u{e8ac}",
            "\u{e8b1}", "\u{e8d6}", "\u{e8fd}", "\u{e921}", "\u{e995}", "\u{eb51}", "\u{eb52}",
            "\u{f3b1}", "\u{f5b0}", "\u{f8ae}",
        ] {
            let svg = symbol(glyph);
            assert_ne!(svg, symbol(""), "{glyph:?}");
            let image = renderer.render_single_frame(svg, 1.).unwrap();
            assert!(
                image
                    .as_bytes(0)
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] != 0)
            );
        }
    }
}
