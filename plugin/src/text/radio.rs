use std::sync::{Arc, LazyLock};

use super::{TextLayout, GLOBAL_FONT_CTX, THREAD_LAYOUT_CTX};
use crate::mesh::Color;

const RADIO_FONT_STACK: &[parley::FontFamilyName<'_>] = &[
    parley::FontFamilyName::named("Barlow Condensed"),
    parley::FontFamilyName::named("IBM Plex Mono"),
    parley::FontFamilyName::named("Noto Color Emoji"),
    parley::FontFamilyName::named("DarkIRC Emoji"),
];

static RADIO_FONT_CTX: LazyLock<parley::FontContext> = LazyLock::new(|| {
    let mut font_ctx = GLOBAL_FONT_CTX.clone();

    let font_data =
        include_bytes!("../plugin/radio/font/BarlowCondensed_400Regular.ttf") as &[u8];

    font_ctx.collection.register_fonts(peniko::Blob::new(Arc::new(font_data)), None);

    font_ctx
});

fn layout(
    text: &str,
    color: Color,
    size: f32,
    lineheight: f32,
    letter_spacing: f32,
    window_scale: f32,
    width: Option<f32>,
) -> TextLayout {
    THREAD_LAYOUT_CTX.with(|layout_ctx| {
        let mut layout_ctx = layout_ctx.borrow_mut();
        let mut font_ctx = RADIO_FONT_CTX.clone();

        let mut builder = layout_ctx.ranged_builder(&mut font_ctx, text, window_scale, false);

        builder.push_default(parley::LineHeight::FontSizeRelative(lineheight));
        builder.push_default(parley::StyleProperty::FontSize(size));
        builder.push_default(parley::StyleProperty::from(RADIO_FONT_STACK));
        builder.push_default(parley::StyleProperty::Brush(color));
        builder.push_default(parley::StyleProperty::LetterSpacing(letter_spacing));
        builder.push_default(parley::StyleProperty::OverflowWrap(parley::OverflowWrap::Normal));

        let mut layout: parley::Layout<Color> = builder.build(text);

        layout.break_all_lines(width.map(|value| value * window_scale));

        layout.align(parley::Alignment::Center, parley::AlignmentOptions::default());

        TextLayout { layout, scale: window_scale }
    })
}

pub fn make_layout(
    text: &str,
    color: Color,
    font_size: f32,
    lineheight: f32,
    letter_spacing: f32,
    window_scale: f32,
    width: f32,
) -> TextLayout {
    let width = width.max(1.);
    let available = width * 0.90;

    let cleaned = text.replace(['\r', '\n', '\t'], " ");
    let text = cleaned.trim();

    let measure = |value: &str, size: f32| {
        layout(value, color, size, lineheight, letter_spacing, window_scale, None).width()
    };

    let render = |value: &str, size: f32| {
        layout(value, color, size, lineheight, letter_spacing, window_scale, Some(width))
    };

    let measured = measure(text, font_size);

    if measured <= available {
        return render(text, font_size)
    }

    let minimum = font_size * 0.80;

    let size = (font_size * available / measured).clamp(minimum, font_size);

    if measure(text, size) <= available {
        return render(text, size)
    }

    let ellipsis = "…";

    if measure(ellipsis, minimum) > available {
        return render("", minimum)
    }

    let boundaries: Vec<usize> =
        text.char_indices().map(|(index, _)| index).chain(std::iter::once(text.len())).collect();

    let mut low = 0;
    let mut high = boundaries.len() - 1;

    while low < high {
        let middle = (low + high).div_ceil(2);

        let candidate = format!("{}{}", text[..boundaries[middle]].trim_end(), ellipsis,);

        if measure(&candidate, minimum) <= available {
            low = middle;
        } else {
            high = middle - 1;
        }
    }

    let fitted = format!("{}{}", text[..boundaries[low]].trim_end(), ellipsis,);

    render(&fitted, minimum)
}
