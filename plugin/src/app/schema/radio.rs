use super::menu::ui_consts::{BTN_COL_H, CHANNEL_LABEL_X, WALLET_SQUARE};

use crate::{
    app::{
        node::{
            create_button, create_layer, create_shortcut, create_singleline_edit, create_slider,
            create_text, create_vector_art,
        },
        App,
    },
    expr,
    gfx::gfxtag,
    prop::{PropertyAtomicGuard, PropertyFloat32, PropertyStr, Role},
    scene::{Pimpl, SceneNodePtr, Slot},
    ui::{
        BaseEdit, BaseEditType, Button, Layer, ShapeVertex, Shortcut, Slider, Text, VectorArt,
        VectorShape,
    },
    util::i18n::I18nBabelFish,
};

use crate::plugin::radio::{
    load_endpoint, save_endpoint, validate_endpoint, PlaybackState, VisualizerFrame,
    DEFAULT_ENDPOINT,
};

mod stations;

use crate::plugin::radio::stations::StationDirectory;

#[cfg(any(target_os = "android", feature = "emulate-android"))]
const SCALE: f32 = 2.5;

#[cfg(not(any(target_os = "android", feature = "emulate-android")))]
const SCALE: f32 = 1.;

const RADIO_MINT: [f32; 4] = [0.65, 1., 0.85, 1.];
const RADIO_CYAN: [f32; 4] = [0., 0.94, 1., 1.];
const RADIO_BORDER: [f32; 4] = [0.32, 0.68, 0.62, 1.];

fn shape_line(shape: &mut VectorShape, from: [f32; 2], to: [f32; 2], width: f32, color: [f32; 4]) {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let length = (dx * dx + dy * dy).sqrt();

    if length == 0. {
        return
    }

    let nx = -dy / length * width / 2.;
    let ny = dx / length * width / 2.;

    shape.join(VectorShape {
        verts: vec![
            ShapeVertex::from_xy(from[0] + nx, from[1] + ny, color),
            ShapeVertex::from_xy(from[0] - nx, from[1] - ny, color),
            ShapeVertex::from_xy(to[0] - nx, to[1] - ny, color),
            ShapeVertex::from_xy(to[0] + nx, to[1] + ny, color),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
    });
}

fn shape_outline(shape: &mut VectorShape, points: &[[f32; 2]], width: f32, color: [f32; 4]) {
    for pair in points.windows(2) {
        shape_line(shape, pair[0], pair[1], width, color);
    }
}

#[derive(Clone, Copy)]
enum RadioIcon {
    Play,
    Stop,
    Mute,
    Unmute,
}

fn control_shape(icon: RadioIcon, color: [f32; 4]) -> VectorShape {
    let mut shape = VectorShape::new();

    let background = [0.025, 0.065, 0.075, 0.90];

    shape.join(VectorShape {
        verts: vec![
            ShapeVertex::from_xy(-0.65, -0.85, background),
            ShapeVertex::from_xy(0.65, -0.85, background),
            ShapeVertex::from_xy(1., 0., background),
            ShapeVertex::from_xy(0.65, 0.85, background),
            ShapeVertex::from_xy(-0.65, 0.85, background),
            ShapeVertex::from_xy(-1., 0., background),
        ],
        indices: vec![0, 1, 2, 0, 2, 3, 0, 3, 4, 0, 4, 5],
    });

    shape_outline(
        &mut shape,
        &[
            [-0.65, -0.85],
            [0.65, -0.85],
            [1., 0.],
            [0.65, 0.85],
            [-0.65, 0.85],
            [-1., 0.],
            [-0.65, -0.85],
        ],
        0.035,
        RADIO_BORDER,
    );

    match icon {
        RadioIcon::Play => {
            shape_outline(
                &mut shape,
                &[[-0.25, -0.4], [0.45, 0.], [-0.25, 0.4], [-0.25, -0.4]],
                0.055,
                color,
            );
        }

        RadioIcon::Stop => {
            shape_outline(
                &mut shape,
                &[[-0.3, -0.3], [0.3, -0.3], [0.3, 0.3], [-0.3, 0.3], [-0.3, -0.3]],
                0.055,
                color,
            );
        }

        RadioIcon::Mute | RadioIcon::Unmute => {
            shape_outline(
                &mut shape,
                &[
                    [-0.5, -0.15],
                    [-0.25, -0.15],
                    [0.05, -0.4],
                    [0.05, 0.4],
                    [-0.25, 0.15],
                    [-0.5, 0.15],
                    [-0.5, -0.15],
                ],
                0.05,
                color,
            );

            if matches!(icon, RadioIcon::Unmute) {
                shape_line(&mut shape, [0.2, -0.2], [0.55, 0.2], 0.055, color);

                shape_line(&mut shape, [0.55, -0.2], [0.2, 0.2], 0.055, color);
            } else {
                for radius in [0.25, 0.45] {
                    shape_outline(
                        &mut shape,
                        &[[radius, -radius], [radius + 0.15, 0.], [radius, radius]],
                        0.045,
                        color,
                    );
                }
            }
        }
    }

    shape
}

const VISUALIZER_SIZE: f32 = 112.;

fn pulse_delta_shape(frame: &VisualizerFrame, color: [f32; 4]) -> VectorShape {
    let mut shape = VectorShape::new();

    let color = if color == PlaybackState::Playing.color() {
        [66. / 255., 233. / 255., 1., 1.]
    } else {
        color
    };

    let violet = [137. / 255., 117. / 255., 1., 1.];
    let magenta = [240. / 255., 91. / 255., 1., 1.];
    let lavender = [192. / 255., 164. / 255., 1., 1.];
    let pink = [1., 66. / 255., 125. / 255., 1.];

    let top = -0.85;
    let bottom = 1.;
    let width = 0.95;
    let center = (2. * top + bottom) / 3.;

    let [bass, low_mid, mid, high] = frame.bands;

    // Outer playback-state triangle.
    shape_outline(
        &mut shape,
        &[[-width, top], [width, top], [0., bottom], [-width, top]],
        0.045,
        color,
    );

    // Interlocking frequency-reactive triangles.
    for (base, energy, secondary_energy, palette, secondary_palette) in [
        (0.78_f32, low_mid, mid, violet, magenta),
        (0.52, high, high, lavender, lavender),
        (0.26, bass, bass, pink, pink),
    ] {
        let scale = base * (0.85 + energy * 0.15);

        let left = [-width * scale, center + (top - center) * scale];
        let right = [width * scale, center + (top - center) * scale];
        let tip = [0., center + (bottom - center) * scale];

        let brightness = 0.88 + energy * 0.12;

        let mesh_color =
            [palette[0] * brightness, palette[1] * brightness, palette[2] * brightness, palette[3]];

        shape_outline(&mut shape, &[left, right, tip, left], 0.025, mesh_color);

        let middle = [(left[0] + tip[0]) / 2., (left[1] + tip[1]) / 2.];

        let opposite = [(right[0] + tip[0]) / 2., (right[1] + tip[1]) / 2.];

        let secondary_brightness = 0.88 + secondary_energy * 0.12;

        let secondary_color = [
            secondary_palette[0] * secondary_brightness,
            secondary_palette[1] * secondary_brightness,
            secondary_palette[2] * secondary_brightness,
            secondary_palette[3],
        ];

        shape_outline(
            &mut shape,
            &[[0., left[1]], middle, opposite, [0., left[1]]],
            0.018,
            secondary_color,
        );
    }

    shape
}

async fn label(
    app: &App,
    parent: &SceneNodePtr,
    i18n_fish: &I18nBabelFish,
    name: &str,
    text: &str,
    y: f32,
    font_size: f32,
) -> SceneNodePtr {
    row_label(app, parent, i18n_fish, name, text, y, font_size, 0, 1).await
}

async fn row_label(
    app: &App,
    parent: &SceneNodePtr,
    i18n_fish: &I18nBabelFish,
    name: &str,
    text: &str,
    y: f32,
    font_size: f32,
    column: u32,
    columns: u32,
) -> SceneNodePtr {
    let atom = &mut PropertyAtomicGuard::none();

    let node = create_text(name);
    let prop = node.get_property("rect").unwrap();

    let mut cc = expr::Compiler::new();

    cc.add_const_f32("COLUMN", column as f32);
    cc.add_const_f32("COLUMNS", columns as f32);

    prop.set_default_expr(0, cc.compile("w * COLUMN / COLUMNS").unwrap()).unwrap();
    prop.set_default_f32(1, y * SCALE).unwrap();
    prop.set_default_expr(2, cc.compile("w / COLUMNS").unwrap()).unwrap();
    prop.set_default_f32(3, 40. * SCALE).unwrap();

    let (color, size) = match name {
        "radio_station_heading" => ([0.35, 1., 0.80, 1.], font_size),
        "radio_track_heading" => ([0.96, 1., 0.99, 1.], font_size),
        "radio_artist_heading" => ([0.55, 0.95, 0.89, 1.], font_size),
        "apply_label" | "add_label" | "done_label" => ([0.70, 1., 0.86, 1.], font_size.max(15.)),
        "edit_label" | "edit_name_label" => ([0.55, 0.95, 1., 1.], font_size.max(13.)),
        "clear_label" => ([1., 0.64, 0.69, 1.], font_size.max(14.)),
        "cancel_label" | "back_label" => ([0.88, 0.93, 0.96, 1.], font_size.max(14.)),
        "copy_label" | "paste_label" | "default_label" => (RADIO_MINT, font_size.max(14.)),
        "feedback" => ([0.83, 0.96, 0.93, 1.], font_size.max(12.)),
        _ => ([0.47, 1., 0.75, 1.], font_size),
    };

    node.get_property("font_size").unwrap().set_default_f32(0, size * SCALE).unwrap();

    node.get_property("text_color").unwrap().set_default_f32_multi(&color).unwrap();

    node.set_property_str(atom, Role::App, "text", text).unwrap();
    node.set_property_enum(atom, Role::App, "text_align", "center").unwrap();

    node.set_property_u32(atom, Role::App, "z_index", 2).unwrap();

    let window_scale = PropertyFloat32::wrap(
        &app.sg_root.lookup_node("/setting").unwrap(),
        Role::Internal,
        "win.scale",
        0,
    )
    .unwrap();

    let custom_layout =
        matches!(name, "radio_station_heading" | "radio_track_heading" | "radio_artist_heading");

    let node = node
        .setup(|me| {
            Text::new_with_layout(
                me,
                window_scale,
                app.renderer.clone(),
                i18n_fish.clone(),
                app.redraw_trigger.clone(),
                if custom_layout { Some(crate::text::radio::make_layout) } else { None },
            )
        })
        .await;

    parent.link(node.clone());

    node
}

async fn button(
    app: &App,
    parent: &SceneNodePtr,
    name: &str,
    y: f32,
) -> smol::channel::Receiver<Vec<u8>> {
    row_button(app, parent, name, y, 0, 1).await
}

async fn row_button(
    app: &App,
    parent: &SceneNodePtr,
    name: &str,
    y: f32,
    column: u32,
    columns: u32,
) -> smol::channel::Receiver<Vec<u8>> {
    let atom = &mut PropertyAtomicGuard::none();

    let node = create_button(name);

    node.set_property_bool(atom, Role::App, "is_active", true).unwrap();

    let prop = node.get_property("rect").unwrap();

    let mut cc = expr::Compiler::new();

    cc.add_const_f32("COLUMN", column as f32);
    cc.add_const_f32("COLUMNS", columns as f32);

    prop.set_default_expr(0, cc.compile("w * COLUMN / COLUMNS").unwrap()).unwrap();
    prop.set_default_f32(1, y * SCALE).unwrap();
    prop.set_default_expr(2, cc.compile("w / COLUMNS").unwrap()).unwrap();
    prop.set_default_f32(3, 40. * SCALE).unwrap();

    let (slot, receiver) = Slot::new(name);

    node.register("click", slot).unwrap();

    let node =
        node.setup(|me| Button::new(me, app.renderer.clone(), app.redraw_trigger.clone())).await;

    parent.link(node);

    receiver
}

fn replace_endpoint_text(endpoint: &SceneNodePtr, text: &str) {
    {
        let atom = &mut PropertyAtomicGuard::none();

        endpoint.set_property_str(atom, Role::App, "text", text).unwrap();
    }

    if let Pimpl::Edit(edit) = endpoint.pimpl() {
        edit.on_text_prop_changed();
        edit.reset_scroll();
    }
}

async fn station_input(
    app: &App,
    parent: &SceneNodePtr,
    i18n_fish: &I18nBabelFish,
    name: &str,
    placeholder: &str,
) -> SceneNodePtr {
    let atom = &mut PropertyAtomicGuard::none();

    let node = create_singleline_edit(name);

    node.set_property_bool(atom, Role::App, "is_active", true).unwrap();
    node.set_property_bool(atom, Role::App, "is_focused", false).unwrap();

    let mut cc = expr::Compiler::new();
    let prop = node.get_property("rect").unwrap();

    prop.set_default_f32(0, 20. * SCALE).unwrap();
    prop.set_default_f32(1, 0.).unwrap();

    cc.add_const_f32("ENDPOINT_PAD", 40. * SCALE);

    prop.clone()
        .set_expr(atom, Role::App, 2, cc.compile("parent_w - ENDPOINT_PAD").unwrap())
        .unwrap();

    prop.set_default_f32(3, 48. * SCALE).unwrap();

    node.set_property_str(atom, Role::App, "text", "").unwrap();

    node.set_property_str(atom, Role::App, "placeholder_text", placeholder).unwrap();

    node.get_property("placeholder_color")
        .unwrap()
        .set_default_f32_multi(&[0.72, 0.85, 0.84, 0.90])
        .unwrap();

    node.get_property("font_size").unwrap().set_default_f32(0, 15. * SCALE).unwrap();

    node.get_property("baseline").unwrap().set_default_f32(0, 22. * SCALE).unwrap();

    node.set_property_f32(atom, Role::App, "cursor_ascent", 20. * SCALE).unwrap();
    node.set_property_f32(atom, Role::App, "cursor_descent", 5. * SCALE).unwrap();
    node.set_property_f32(atom, Role::App, "select_ascent", 20. * SCALE).unwrap();
    node.set_property_f32(atom, Role::App, "select_descent", 5. * SCALE).unwrap();

    node.set_property_u32(atom, Role::App, "z_index", 3).unwrap();
    node.set_property_u32(atom, Role::App, "priority", 2).unwrap();

    let theme = app.sg_root.lookup_node("/theme").unwrap();

    for (property, token) in [
        ("text_color", "edit.text_color"),
        ("text_hi_color", "edit.text_hi_color"),
        ("cursor_color", "edit.cursor_color"),
        ("hi_bg_color", "edit.hi_bg_color"),
        ("action_fg_color", "edit.action_fg_color"),
        ("action_bg_color", "edit.action_bg_color"),
    ] {
        crate::theme::wire_color(&node, property, &theme, token).unwrap();
    }

    let window_scale = PropertyFloat32::wrap(
        &app.sg_root.lookup_node("/setting").unwrap(),
        Role::Internal,
        "win.scale",
        0,
    )
    .unwrap();

    let node = node
        .setup(|me| {
            BaseEdit::new(
                me,
                window_scale,
                app.renderer.clone(),
                i18n_fish.clone(),
                app.redraw_trigger.clone(),
                BaseEditType::SingleLine,
                app.ex.clone(),
            )
        })
        .await;

    let Pimpl::Edit(edit) = node.pimpl() else { panic!("Invalid radio endpoint editor") };

    edit.on_text_prop_changed();
    edit.reset_scroll();

    parent.link(node.clone());

    node
}

async fn radio_art(
    app: &App,
    parent: &SceneNodePtr,
    name: &str,
    y: f32,
    column: u32,
    columns: u32,
    size: f32,
    shape: VectorShape,
) -> SceneNodePtr {
    let atom = &mut PropertyAtomicGuard::none();

    let node = create_vector_art(name);
    let prop = node.get_property("rect").unwrap();

    let mut cc = expr::Compiler::new();

    cc.add_const_f32("COLUMN", column as f32);
    cc.add_const_f32("COLUMNS", columns as f32);

    prop.set_default_expr(0, cc.compile("w * (COLUMN + 0.5) / COLUMNS").unwrap()).unwrap();

    prop.set_default_f32(1, y * SCALE).unwrap();
    prop.set_default_f32(2, size * SCALE).unwrap();
    prop.set_default_f32(3, size * SCALE).unwrap();

    node.set_property_u32(atom, Role::App, "z_index", 3).unwrap();

    node.set_property_shape(atom, Role::App, "shape", shape.scaled(size * SCALE)).unwrap();

    let node =
        node.setup(|me| VectorArt::new(me, app.renderer.clone(), app.redraw_trigger.clone())).await;

    parent.link(node.clone());

    node
}

fn short_endpoint(endpoint: &str) -> String {
    let Ok(url) = validate_endpoint(endpoint) else { return "INVALID ENDPOINT".into() };

    let Some(host) = url.host_str() else { return "INVALID ENDPOINT".into() };

    let port = url.port().unwrap_or(19080);

    if host.len() <= 24 {
        return format!("{host}:{port}")
    }

    format!("{}...{}:{port}", &host[..8], &host[host.len() - 12..],)
}

fn short_metadata(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let mut output: String = chars.by_ref().take(limit).collect();

    if chars.next().is_some() {
        output.push('…');
    }

    output
}

fn format_duration(duration: std::time::Duration) -> String {
    let seconds = duration.as_secs();

    format!("{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60,)
}

fn format_audio(format: Option<(u16, u32)>) -> String {
    let Some((channels, sample_rate)) = format else { return "NO AUDIO".into() };

    let channels = match channels {
        1 => "MONO".into(),
        2 => "STEREO".into(),
        count => format!("{count} CH"),
    };

    format!("VORBIS / {} kHz / {channels}", sample_rate as f32 / 1000.,)
}

fn set_visible(atom: &mut PropertyAtomicGuard, node: &SceneNodePtr, visible: bool) {
    node.set_property_bool(atom, Role::App, "is_visible", visible).unwrap();
}

async fn radio_layer(app: &App, parent: &SceneNodePtr, name: &str, visible: bool) -> SceneNodePtr {
    let atom = &mut PropertyAtomicGuard::none();

    let node = create_layer(name);
    let prop = node.get_property("rect").unwrap();

    prop.set_default_f32(0, 0.).unwrap();
    prop.set_default_f32(1, 0.).unwrap();
    prop.set_default_expr(2, expr::load_var("w")).unwrap();
    prop.set_default_expr(3, expr::load_var("h")).unwrap();

    node.set_property_bool(atom, Role::App, "is_visible", visible).unwrap();

    node.set_property_u32(atom, Role::App, "z_index", 2).unwrap();
    node.set_property_u32(atom, Role::App, "priority", 2).unwrap();

    let node =
        node.setup(|me| Layer::new(me, app.renderer.clone(), app.redraw_trigger.clone())).await;

    parent.link(node.clone());

    node
}

async fn back_button(
    app: &App,
    parent: &SceneNodePtr,
    name: &str,
) -> smol::channel::Receiver<Vec<u8>> {
    use super::settings::ui_consts::{
        BACKARROW_BG_W, BACKARROW_SCALE, BACKARROW_X, BACKARROW_Y, SETTING_LABEL_LINESPACE,
    };

    let atom = &mut PropertyAtomicGuard::none();

    let node = create_vector_art("back_btn_bg");
    let prop = node.get_property("rect").unwrap();

    prop.set_default_f32(0, BACKARROW_X).unwrap();
    prop.set_default_f32(1, BACKARROW_Y).unwrap();
    prop.set_default_f32(2, 0.).unwrap();
    prop.set_default_f32(3, 0.).unwrap();

    node.set_property_u32(atom, Role::App, "z_index", 3).unwrap();

    let shape = crate::shape::create_back_arrow([0., 1., 1., 1.]).scaled(BACKARROW_SCALE);

    node.get_property("shape").unwrap().set_default_shape(0, shape).unwrap();

    let node =
        node.setup(|me| VectorArt::new(me, app.renderer.clone(), app.redraw_trigger.clone())).await;

    parent.link(node);

    let node = create_button(name);

    node.set_property_bool(atom, Role::App, "is_active", true).unwrap();

    let prop = node.get_property("rect").unwrap();

    prop.set_default_f32(0, 0.).unwrap();
    prop.set_default_f32(1, 0.).unwrap();
    prop.set_default_f32(2, BACKARROW_BG_W).unwrap();
    prop.set_default_f32(3, SETTING_LABEL_LINESPACE).unwrap();

    let (slot, receiver) = Slot::new(name);

    node.register("click", slot).unwrap();

    let node =
        node.setup(|me| Button::new(me, app.renderer.clone(), app.redraw_trigger.clone())).await;

    parent.link(node);

    receiver
}

async fn back_shortcut(app: &App, parent: &SceneNodePtr, button_name: &str) {
    let atom = &mut PropertyAtomicGuard::none();

    let node = create_shortcut("radio_back_shortcut");

    #[cfg(target_os = "android")]
    node.set_property_str(atom, Role::App, "key", "back").unwrap();

    #[cfg(target_os = "macos")]
    node.set_property_str(atom, Role::App, "key", "logo+left").unwrap();

    #[cfg(all(not(target_os = "android"), not(target_os = "macos")))]
    node.set_property_str(atom, Role::App, "key", "alt+left").unwrap();

    node.set_property_u32(atom, Role::App, "priority", 10).unwrap();

    let (slot, receiver) = Slot::new("radio_back_pressed");

    node.register("shortcut", slot).unwrap();

    let button = parent.lookup_node(button_name).unwrap();

    let task = app.ex.spawn(async move {
        while receiver.recv().await.is_ok() {
            button.trigger("click", vec![]).await.unwrap();
        }
    });

    parent.push_task(task);

    let node = node.setup(|me| Shortcut::new(me)).await;

    parent.link(node);
}

#[derive(Clone, Copy)]
enum StationSurface {
    Primary,
    Edit,
    Standard,
    Clear,
    Secondary,
    Input,
    Feedback,
}

async fn station_surfaces(
    app: &App,
    parent: &SceneNodePtr,
    surfaces: &[(f32, u32, u32, StationSurface)],
) {
    let atom = &mut PropertyAtomicGuard::none();

    let node = create_vector_art("station_surfaces");
    let rect = node.get_property("rect").unwrap();
    let cc = expr::Compiler::new();

    rect.set_default_f32(0, 0.).unwrap();
    rect.set_default_f32(1, 0.).unwrap();
    rect.set_default_expr(2, cc.compile("w").unwrap()).unwrap();
    rect.set_default_expr(3, cc.compile("h").unwrap()).unwrap();

    let mut shape = VectorShape::new();

    for &(position, column, columns, style) in surfaces {
        let (background, border) = match style {
            StationSurface::Primary => ([0.025, 0.22, 0.16, 0.96], [0.32, 1., 0.72, 0.95]),
            StationSurface::Edit => ([0.025, 0.12, 0.15, 0.96], [0.15, 0.85, 0.94, 0.90]),
            StationSurface::Standard => ([0.025, 0.075, 0.09, 0.95], [0.27, 0.66, 0.63, 0.90]),
            StationSurface::Clear => ([0.22, 0.035, 0.075, 0.96], [0.94, 0.31, 0.43, 0.95]),
            StationSurface::Secondary => ([0.055, 0.075, 0.09, 0.95], [0.55, 0.66, 0.70, 0.85]),
            StationSurface::Input => ([0.018, 0.045, 0.055, 0.94], [0.23, 0.80, 0.72, 0.90]),
            StationSurface::Feedback => ([0.015, 0.035, 0.045, 0.88], [0., 0., 0., 0.]),
        };

        let (inset, top, bottom) = match style {
            StationSurface::Input => (12., 0., 48.),
            StationSurface::Feedback => (12., -7., 25.),
            _ if columns == 1 => (20., -8., 28.),
            _ => (5., -8., 28.),
        };

        let mut cc = expr::Compiler::new();

        cc.add_const_f32("COLUMN", column as f32);
        cc.add_const_f32("COLUMNS", columns as f32);
        cc.add_const_f32("POSITION", position);
        cc.add_const_f32("INSET", inset * SCALE);
        cc.add_const_f32("TOP", top * SCALE);
        cc.add_const_f32("BOTTOM", bottom * SCALE);
        cc.add_const_f32("EDGE", 1. * SCALE);

        let left = cc.compile("w * COLUMN / COLUMNS + INSET").unwrap();
        let right = cc.compile("w * (COLUMN + 1) / COLUMNS - INSET").unwrap();
        let upper = cc.compile("h * POSITION + TOP").unwrap();
        let lower = cc.compile("h * POSITION + BOTTOM").unwrap();

        shape.add_filled_box(left.clone(), upper.clone(), right.clone(), lower.clone(), background);

        if matches!(style, StationSurface::Feedback) {
            continue
        }

        shape.add_filled_box(
            left.clone(),
            cc.compile("h * POSITION + BOTTOM - EDGE").unwrap(),
            right.clone(),
            lower.clone(),
            border,
        );

        if matches!(style, StationSurface::Input) {
            continue
        }

        shape.add_filled_box(
            left.clone(),
            upper.clone(),
            right.clone(),
            cc.compile("h * POSITION + TOP + EDGE").unwrap(),
            border,
        );

        shape.add_filled_box(
            left,
            upper.clone(),
            cc.compile("w * COLUMN / COLUMNS + INSET + EDGE").unwrap(),
            lower.clone(),
            border,
        );

        shape.add_filled_box(
            cc.compile("w * (COLUMN + 1) / COLUMNS - INSET - EDGE").unwrap(),
            upper,
            right,
            lower,
            border,
        );
    }

    node.set_property_u32(atom, Role::App, "z_index", 1).unwrap();
    node.set_property_shape(atom, Role::App, "shape", shape).unwrap();

    let node =
        node.setup(|me| VectorArt::new(me, app.renderer.clone(), app.redraw_trigger.clone())).await;

    parent.link(node);
}

fn position_console_node(parent: &SceneNodePtr, name: &str, position: f32) {
    let atom = &mut PropertyAtomicGuard::none();

    let Some(node) = parent.lookup_node(&format!("/{name}")) else {
        tracing::error!("Radio layout node not found: {name}");

        return
    };

    let Some(prop) = node.get_property("rect") else {
        tracing::error!("Radio layout node has no rect property: {name}");

        return
    };

    let mut cc = expr::Compiler::new();

    cc.add_const_f32("POSITION", position);

    // Single-line editors expose their parent dimensions explicitly.
    let expression = match name {
        "station_name" | "station_endpoint" => "parent_h * POSITION",
        _ => "h * POSITION",
    };

    prop.set_expr(atom, Role::App, 1, cc.compile(expression).unwrap()).unwrap();
}

pub async fn make(app: &App, content: SceneNodePtr, i18n_fish: &I18nBabelFish) {
    let atom = &mut PropertyAtomicGuard::none();

    let layer = radio_layer(app, &content, "radio_layer", false).await;
    let console = radio_layer(app, &layer, "console", true).await;
    let station = radio_layer(app, &layer, "station", false).await;

    let directory = match StationDirectory::load() {
        Ok(directory) => directory,

        Err(err) => {
            tracing::error!("Unable to load radio station directory: {err}");

            return
        }
    };

    let selected = std::sync::Arc::new(parking_lot::Mutex::new(
        directory.selected().map(|station| station.endpoint.clone()).unwrap_or_default(),
    ));

    let directory = std::sync::Arc::new(parking_lot::Mutex::new(directory));

    // Radio console

    let back = back_button(app, &console, "back_btn").await;

    back_shortcut(app, &console, "/back_btn").await;

    let station_title =
        label(app, &console, i18n_fish, "radio_station_heading", "DRK RADIO", 40., 25.).await;

    let track_title = label(app, &console, i18n_fish, "radio_track_heading", "", 0., 21.).await;

    let track_artist = label(app, &console, i18n_fish, "radio_artist_heading", "", 0., 16.).await;

    let status =
        label(app, &console, i18n_fish, "status", app.radio.playback_state().label(), 250., 15.)
            .await;

    let visualizer = radio_art(
        app,
        &console,
        "visualizer",
        220.,
        0,
        1,
        VISUALIZER_SIZE,
        pulse_delta_shape(&VisualizerFrame::default(), app.radio.playback_state().color()),
    )
    .await;

    let format = label(app, &console, i18n_fish, "format", "NO AUDIO", 335., 12.).await;

    let duration = label(app, &console, i18n_fish, "duration", "00:00:00", 365., 12.).await;

    let stop_icon = radio_art(
        app,
        &console,
        "stop_icon",
        435.,
        0,
        3,
        23.,
        control_shape(RadioIcon::Stop, RADIO_MINT),
    )
    .await;

    let play_icon = radio_art(
        app,
        &console,
        "play_icon",
        435.,
        1,
        3,
        27.,
        control_shape(RadioIcon::Play, RADIO_MINT),
    )
    .await;

    let mute_icon = radio_art(
        app,
        &console,
        "mute_icon",
        435.,
        2,
        3,
        23.,
        control_shape(RadioIcon::Mute, RADIO_MINT),
    )
    .await;

    let stop = row_button(app, &console, "stop_btn", 415., 0, 3).await;
    let play = row_button(app, &console, "play_btn", 415., 1, 3).await;
    let mute = row_button(app, &console, "mute_btn", 415., 2, 3).await;

    for name in ["stop_btn", "play_btn", "mute_btn"] {
        let node = console.lookup_node(&format!("/{name}")).unwrap();
        let prop = node.get_property("rect").unwrap();

        prop.set_default_f32(1, 400. * SCALE).unwrap();
        prop.set_default_f32(3, 70. * SCALE).unwrap();

        node.set_property_u32(atom, Role::App, "priority", 5).unwrap();
    }

    let volume_label =
        label(app, &console, i18n_fish, "volume_label", "VOLUME 50%", 475., 13.).await;

    let node = create_slider("volume_slider");

    node.set_property_bool(atom, Role::App, "is_active", true).unwrap();
    node.set_property_f32(atom, Role::App, "min", 0.).unwrap();
    node.set_property_f32(atom, Role::App, "max", 1.).unwrap();
    node.set_property_f32(atom, Role::App, "step", 0.01).unwrap();
    node.set_property_f32(atom, Role::App, "value", app.radio.volume()).unwrap();

    let prop = node.get_property("rect").unwrap();
    let cc = expr::Compiler::new();

    prop.set_default_expr(0, cc.compile("w / 8").unwrap()).unwrap();
    prop.set_default_f32(1, 515. * SCALE).unwrap();
    prop.set_default_expr(2, cc.compile("w * 0.75").unwrap()).unwrap();
    prop.set_default_f32(3, 40. * SCALE).unwrap();

    node.set_property_u32(atom, Role::App, "z_index", 2).unwrap();

    let mut thumb = crate::shape::create_thumb([1., 1., 1., 1.]);

    thumb.join(crate::shape::create_circle(RADIO_CYAN).scaled(0.65));

    node.set_property_shape(atom, Role::App, "thumb_shape", thumb).unwrap();

    let value = node.get_property("value").unwrap();
    let subscription = value.subscribe_modify();

    let slider =
        node.setup(|me| Slider::new(me, app.renderer.clone(), app.redraw_trigger.clone())).await;

    console.link(slider.clone());

    label(app, &console, i18n_fish, "transport", "NATIVE DARKFI / TOR", 0., 11.).await;

    label(app, &console, i18n_fish, "change_label", "SAVED STATIONS", 0., 16.).await;

    let mut backing = VectorShape::new();

    let background = [0.025, 0.065, 0.075, 0.90];

    backing.join(VectorShape {
        verts: vec![
            ShapeVertex::from_xy(-3.5, -0.7, background),
            ShapeVertex::from_xy(3.5, -0.7, background),
            ShapeVertex::from_xy(3.5, 0.9, background),
            ShapeVertex::from_xy(-3.5, 0.9, background),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
    });

    shape_outline(
        &mut backing,
        &[[-3.5, -0.7], [3.5, -0.7], [3.5, 0.9], [-3.5, 0.9], [-3.5, -0.7]],
        0.035,
        RADIO_BORDER,
    );

    let stations_backing =
        radio_art(app, &console, "stations_backing", 0., 0, 1, 23., backing).await;

    stations_backing.set_property_u32(atom, Role::App, "z_index", 1).unwrap();

    let change = button(app, &console, "change_btn", 0.).await;

    for (name, position) in [
        ("radio_station_heading", 0.065),
        ("visualizer", 0.235),
        ("status", 0.385),
        ("radio_track_heading", 0.422),
        ("radio_artist_heading", 0.462),
        ("format", 0.495),
        ("duration", 0.530),
        ("stop_icon", 0.600),
        ("play_icon", 0.600),
        ("mute_icon", 0.600),
        ("stop_btn", 0.560),
        ("play_btn", 0.560),
        ("mute_btn", 0.560),
        ("volume_label", 0.660),
        ("volume_slider", 0.710),
        ("change_label", 0.825),
        ("change_btn", 0.825),
        ("stations_backing", 0.825),
        ("transport", 0.900),
    ] {
        position_console_node(&console, name, position);
    }

    let station_feedback = label(app, &console, i18n_fish, "station_feedback", "", 0., 11.).await;

    position_console_node(&console, "station_feedback", 0.945);

    // Station configuration

    station_surfaces(
        app,
        &station,
        &[
            (0.190, 0, 1, StationSurface::Input),
            (0.350, 0, 1, StationSurface::Input),
            (0.450, 0, 3, StationSurface::Edit),
            (0.450, 1, 3, StationSurface::Edit),
            (0.450, 2, 3, StationSurface::Clear),
            (0.530, 0, 2, StationSurface::Standard),
            (0.530, 1, 2, StationSurface::Standard),
            (0.620, 0, 1, StationSurface::Feedback),
            (0.730, 0, 1, StationSurface::Primary),
            (0.840, 0, 1, StationSurface::Secondary),
        ],
    )
    .await;

    label(app, &station, i18n_fish, "title", "STATION CONFIGURATION", 0., 20.).await;

    label(app, &station, i18n_fish, "name_label", "STATION NAME (OPTIONAL)", 0., 13.).await;

    let station_name_input =
        station_input(app, &station, i18n_fish, "station_name", "Learn from station").await;

    let station_name_text = PropertyStr::wrap(&station_name_input, Role::App, "text", 0).unwrap();

    label(app, &station, i18n_fish, "endpoint_label", "NATIVE STATION ENDPOINT", 0., 13.).await;

    let endpoint = station_input(
        app,
        &station,
        i18n_fish,
        "station_endpoint",
        "tor://hostname.onion:19080",
    )
    .await;

    let endpoint_text = PropertyStr::wrap(&endpoint, Role::App, "text", 0).unwrap();

    row_label(app, &station, i18n_fish, "edit_name_label", "EDIT NAME", 0., 12., 0, 3).await;
    row_label(app, &station, i18n_fish, "edit_label", "EDIT ADDRESS", 0., 12., 1, 3).await;
    row_label(app, &station, i18n_fish, "clear_label", "CLEAR", 0., 12., 2, 3).await;

    let edit_name = row_button(app, &station, "edit_name_btn", 0., 0, 3).await;
    let edit = row_button(app, &station, "edit_btn", 0., 1, 3).await;
    let clear = row_button(app, &station, "clear_btn", 0., 2, 3).await;

    row_label(app, &station, i18n_fish, "copy_label", "COPY", 0., 14., 0, 2).await;
    row_label(app, &station, i18n_fish, "paste_label", "PASTE", 0., 14., 1, 2).await;

    let draft_copy = row_button(app, &station, "copy_btn", 0., 0, 2).await;
    let paste = row_button(app, &station, "paste_btn", 0., 1, 2).await;

    let station_status = label(app, &station, i18n_fish, "status", "", 0., 12.).await;

    label(app, &station, i18n_fish, "apply_label", "SAVE STATION", 0., 16.).await;

    let apply = button(app, &station, "apply_btn", 0.).await;

    label(app, &station, i18n_fish, "cancel_label", "CANCEL", 0., 14.).await;

    let cancel = button(app, &station, "cancel_btn", 0.).await;

    for (name, position) in [
        ("title", 0.065),
        ("name_label", 0.140),
        ("station_name", 0.190),
        ("endpoint_label", 0.300),
        ("station_endpoint", 0.350),
        ("edit_name_label", 0.450),
        ("edit_label", 0.450),
        ("clear_label", 0.450),
        ("edit_name_btn", 0.450),
        ("edit_btn", 0.450),
        ("clear_btn", 0.450),
        ("copy_label", 0.530),
        ("paste_label", 0.530),
        ("copy_btn", 0.530),
        ("paste_btn", 0.530),
        ("status", 0.620),
        ("apply_label", 0.730),
        ("apply_btn", 0.730),
        ("cancel_label", 0.840),
        ("cancel_btn", 0.840),
    ] {
        position_console_node(&station, name, position);
    }

    back_shortcut(app, &station, "/cancel_btn").await;

    let editor_target = std::sync::Arc::new(parking_lot::Mutex::new(None::<String>));

    let station_list = stations::make(
        app,
        &layer,
        console.clone(),
        stations::StationEditor {
            layer: station.clone(),
            endpoint: endpoint.clone(),
            name: station_name_input.clone(),
            feedback: station_status.clone(),
            target: editor_target.clone(),
        },
        selected.clone(),
        directory.clone(),
        i18n_fish,
    )
    .await;

    // Console navigation

    let root = app.sg_root.clone();
    let redraw = app.redraw_trigger.clone();

    let task = app.ex.spawn(async move {
        while back.recv().await.is_ok() {
            let atom = &mut redraw.make_guard(gfxtag!("radio_back"));

            set_visible(atom, &root.lookup_node("/window/content/radio_layer").unwrap(), false);

            set_visible(atom, &root.lookup_node("/window/content/chat").unwrap(), true);
        }
    });

    app.tasks.lock().push(task);

    // Open saved stations

    let console_node = console.clone();
    let list_node = station_list.clone();
    let saved = directory.clone();

    let task = app.ex.spawn(async move {
        while change.recv().await.is_ok() {
            stations::refresh_directory(&list_node, &saved.lock());

            let atom = &mut PropertyAtomicGuard::none();

            set_visible(atom, &console_node, false);
            set_visible(atom, &list_node, true);
        }
    });

    app.tasks.lock().push(task);

    // Edit station fields

    for (receiver, draft, other) in [
        (edit_name, station_name_input.clone(), endpoint.clone()),
        (edit, endpoint.clone(), station_name_input.clone()),
    ] {
        let task = app.ex.spawn(async move {
            while receiver.recv().await.is_ok() {
                let _ = other.call_method("unfocus", vec![]).await;

                if let Err(err) = draft.call_method("focus", vec![]).await {
                    tracing::warn!("Unable to focus radio station field: {err:?}");
                }
            }
        });

        app.tasks.lock().push(task);
    }

    // Clear complete endpoint

    let draft = endpoint.clone();
    let name_draft = station_name_input.clone();

    let task = app.ex.spawn(async move {
        while clear.recv().await.is_ok() {
            let _ = name_draft.call_method("unfocus", vec![]).await;
            let _ = draft.call_method("unfocus", vec![]).await;

            replace_endpoint_text(&draft, "");

            let _ = draft.call_method("focus", vec![]).await;
        }
    });

    app.tasks.lock().push(task);

    // Copy the editable draft

    let text = endpoint_text.clone();

    let task = app.ex.spawn(async move {
        while draft_copy.recv().await.is_ok() {
            crate::util::clipboard::set(&text.get());
        }
    });

    app.tasks.lock().push(task);

    // Replace draft from clipboard

    let draft = endpoint.clone();
    let message = station_status.clone();

    let task = app.ex.spawn(async move {
        while paste.recv().await.is_ok() {
            let Some(text) = crate::util::clipboard::get() else { continue };

            let _ = draft.call_method("unfocus", vec![]).await;

            replace_endpoint_text(&draft, text.trim());

            let atom = &mut PropertyAtomicGuard::none();

            message.set_property_str(atom, Role::App, "text", "ENDPOINT PASTED").unwrap();
        }
    });

    app.tasks.lock().push(task);

    // Validate and persist station configuration

    let radio = app.radio.clone();
    let selected_address = selected.clone();
    let text = endpoint_text.clone();
    let name = station_name_text.clone();
    let draft = endpoint.clone();
    let name_draft = station_name_input.clone();
    let message = station_status.clone();
    let console_node = console.clone();
    let station_node = station.clone();
    let saved = directory.clone();
    let list_node = station_list.clone();
    let target = editor_target.clone();

    let task = app.ex.spawn(async move {
        while apply.recv().await.is_ok() {
            if radio.is_active() {
                continue
            }

            let endpoint = match validate_endpoint(&text.get()) {
                Ok(endpoint) => endpoint,

                Err(_) => {
                    let atom = &mut PropertyAtomicGuard::none();

                    message.set_property_str(atom, Role::App, "text", "INVALID ENDPOINT").unwrap();

                    continue
                }
            };

            let original = target.lock().clone();

            let result = {
                let mut current = saved.lock();
                let mut next = current.clone();

                let result = next
                    .update_station(original.as_deref(), endpoint.as_str(), &name.get())
                    .and_then(|_| next.save());

                if result.is_ok() {
                    *current = next;

                    stations::refresh_directory(&list_node, &current);
                }

                result
            };

            if let Err(err) = result {
                tracing::warn!("Unable to save radio station: {err}");

                let atom = &mut PropertyAtomicGuard::none();

                message
                    .set_property_str(atom, Role::App, "text", "INVALID STATION OR SAVE FAILED")
                    .unwrap();

                continue
            }

            let _ = draft.call_method("unfocus", vec![]).await;
            let _ = name_draft.call_method("unfocus", vec![]).await;

            *selected_address.lock() = endpoint.to_string();
            *target.lock() = None;

            let atom = &mut PropertyAtomicGuard::none();

            set_visible(atom, &station_node, false);
            set_visible(atom, &console_node, true);
        }
    });

    app.tasks.lock().push(task);

    // Cancel station configuration

    let draft = endpoint.clone();
    let name_draft = station_name_input.clone();
    let list_node = station_list.clone();
    let station_node = station.clone();
    let target = editor_target.clone();

    let task = app.ex.spawn(async move {
        while cancel.recv().await.is_ok() {
            let _ = draft.call_method("unfocus", vec![]).await;
            let _ = name_draft.call_method("unfocus", vec![]).await;

            *target.lock() = None;

            let atom = &mut PropertyAtomicGuard::none();

            set_visible(atom, &station_node, false);
            set_visible(atom, &list_node, true);
        }
    });

    app.tasks.lock().push(task);

    // Playback controls

    let radio = app.radio.clone();

    #[cfg(not(target_os = "android"))]
    let executor = app.ex.clone();

    let selected_address = selected.clone();
    let message = status.clone();

    let task = app.ex.spawn(async move {
        while play.recv().await.is_ok() {
            if radio.is_active() {
                continue
            }

            let endpoint = selected_address.lock().clone();

            let Ok(endpoint) = validate_endpoint(&endpoint) else {
                let atom = &mut PropertyAtomicGuard::none();

                message.set_property_str(atom, Role::App, "text", "INVALID ENDPOINT").unwrap();

                continue
            };

            #[cfg(target_os = "android")]
            let Some(executor) = crate::GOD.get().map(|god| god._bg_ex.clone()) else {
                tracing::warn!("Radio background runtime is unavailable");
                continue
            };

            if let Err(err) = radio.start(executor.clone(), endpoint) {
                tracing::warn!("Radio startup failed: {err}");

                let atom = &mut PropertyAtomicGuard::none();

                message.set_property_str(atom, Role::App, "text", "START FAILED").unwrap();
            }
        }
    });

    app.tasks.lock().push(task);

    let radio = app.radio.clone();

    let task = app.ex.spawn(async move {
        while stop.recv().await.is_ok() {
            radio.stop();
        }
    });

    app.tasks.lock().push(task);

    let radio = app.radio.clone();

    let task = app.ex.spawn(async move {
        while mute.recv().await.is_ok() {
            radio.toggle_mute();
        }
    });

    app.tasks.lock().push(task);

    let radio = app.radio.clone();

    let task = app.ex.spawn(async move {
        while subscription.receive().await.is_ok() {
            if let Ok(volume) = slider.get_property_f32("value") {
                radio.set_volume(volume);
            }
        }
    });

    app.tasks.lock().push(task);

    // Playback information and local visualization

    let radio = app.radio.clone();
    let redraw = app.redraw_trigger.clone();
    let saved = directory.clone();

    let task = app.ex.spawn(async move {
        let mut previous = None;
        let mut previous_format = None;
        let mut previous_duration = None;
        let mut previous_visualizer = None;
        let mut previous_metadata = None;

        loop {
            if !layer.get_property_bool("is_visible").unwrap() ||
                !console.get_property_bool("is_visible").unwrap()
            {
                previous = None;
                previous_format = None;
                previous_duration = None;
                previous_visualizer = None;
                previous_metadata = None;

                smol::Timer::after(std::time::Duration::from_millis(250)).await;

                continue
            }

            let playback = radio.playback_state();
            let active = radio.is_active();
            let muted = radio.is_muted();
            let volume = (radio.volume() * 100.).round() as u32;

            let current = (playback, active, muted, volume);

            let audio_format = radio.audio_format();
            let elapsed = radio.listening_duration().as_secs();
            let frame = radio.visualizer_frame();

            let metadata = radio.now_playing();

            let station_name = {
                let mut current = saved.lock();

                if let Some(metadata) = &metadata {
                    if let Some(station) =
                        current.selected().filter(|station| station.name.is_empty())
                    {
                        let endpoint = station.endpoint.clone();
                        let mut next = current.clone();

                        if matches!(
                            next.remember_name(&endpoint, metadata.station.as_str()),
                            Ok(true)
                        ) && next.save().is_ok()
                        {
                            *current = next;
                        }
                    }
                }

                let name = current
                    .selected()
                    .map(|station| station.name.as_str())
                    .filter(|name| !name.is_empty())
                    .or_else(|| {
                        metadata
                            .as_ref()
                            .map(|metadata| metadata.station.as_str())
                            .filter(|name| !name.is_empty())
                    })
                    .unwrap_or("RADIO STATION");

                name.to_owned()
            };

            let title = metadata
                .as_ref()
                .map(|metadata| metadata.title.as_str().to_owned())
                .unwrap_or_default();

            let artist = metadata
                .as_ref()
                .map(|metadata| metadata.artist.as_str().to_owned())
                .unwrap_or_default();

            let metadata_display = (station_name, title, artist);

            let duration_text = match &metadata {
                Some(metadata) if metadata.duration > 0 => {
                    format!(
                        "{} / {}",
                        format_duration(std::time::Duration::from_secs(metadata.elapsed)),
                        format_duration(std::time::Duration::from_secs(metadata.duration)),
                    )
                }

                _ => format_duration(std::time::Duration::from_secs(elapsed)),
            };

            let visualizer_state = (playback, frame);

            let display_changed = previous != Some(current) ||
                previous_format != Some(audio_format) ||
                previous_duration.as_ref() != Some(&duration_text) ||
                previous_metadata.as_ref() != Some(&metadata_display) ||
                previous_visualizer != Some(visualizer_state);

            if display_changed {
                let atom = &mut redraw.make_guard(gfxtag!("radio_display"));

                if previous_metadata.as_ref() != Some(&metadata_display) {
                    station_title
                        .set_property_str(atom, Role::App, "text", &metadata_display.0)
                        .unwrap();

                    track_title
                        .set_property_str(atom, Role::App, "text", &metadata_display.1)
                        .unwrap();

                    track_artist
                        .set_property_str(atom, Role::App, "text", &metadata_display.2)
                        .unwrap();

                    previous_metadata = Some(metadata_display);
                }

                if previous != Some(current) {
                    if previous.map(|state: (PlaybackState, bool, bool, u32)| state.0) !=
                        Some(playback)
                    {
                        status.set_property_str(atom, Role::App, "text", playback.label()).unwrap();
                    }

                    play_icon
                        .set_property_shape(
                            atom,
                            Role::App,
                            "shape",
                            control_shape(
                                RadioIcon::Play,
                                if active { playback.color() } else { RADIO_MINT },
                            )
                            .scaled(27. * SCALE),
                        )
                        .unwrap();

                    stop_icon
                        .set_property_shape(
                            atom,
                            Role::App,
                            "shape",
                            control_shape(
                                RadioIcon::Stop,
                                if active { RADIO_MINT } else { playback.color() },
                            )
                            .scaled(23. * SCALE),
                        )
                        .unwrap();

                    mute_icon
                        .set_property_shape(
                            atom,
                            Role::App,
                            "shape",
                            control_shape(
                                if muted { RadioIcon::Unmute } else { RadioIcon::Mute },
                                if muted { RADIO_CYAN } else { RADIO_MINT },
                            )
                            .scaled(23. * SCALE),
                        )
                        .unwrap();

                    volume_label
                        .set_property_str(atom, Role::App, "text", &format!("VOLUME {volume}%"))
                        .unwrap();

                    previous = Some(current);
                }

                if previous_format != Some(audio_format) {
                    format
                        .set_property_str(atom, Role::App, "text", &format_audio(audio_format))
                        .unwrap();

                    previous_format = Some(audio_format);
                }

                if previous_duration.as_ref() != Some(&duration_text) {
                    duration.set_property_str(atom, Role::App, "text", &duration_text).unwrap();

                    previous_duration = Some(duration_text);
                }

                if previous_visualizer != Some(visualizer_state) {
                    visualizer
                        .set_property_shape(
                            atom,
                            Role::App,
                            "shape",
                            pulse_delta_shape(&frame, playback.color())
                                .scaled(VISUALIZER_SIZE * SCALE),
                        )
                        .unwrap();

                    previous_visualizer = Some(visualizer_state);
                }
            }

            let interval = if playback == PlaybackState::Playing && !muted { 50 } else { 200 };

            smol::Timer::after(std::time::Duration::from_millis(interval)).await;
        }
    });

    app.tasks.lock().push(task);
}

#[cfg(feature = "enable-plugin-radio")]
pub async fn setup_radio_button(app: &App, chat_layer: SceneNodePtr, _i18n_fish: &I18nBabelFish) {
    let atom = &mut PropertyAtomicGuard::none();

    let menu_layer = chat_layer.lookup_node("/menu_layer").unwrap();

    let mainbtn_layer = chat_layer.lookup_node("/menu_layer/mainbtn_layer").unwrap();

    let mut cc = expr::Compiler::new();

    cc.add_const_f32("RADIO_SIZE", WALLET_SQUARE);
    cc.add_const_f32("BTN_COL_H", BTN_COL_H);
    cc.add_const_f32("CHANNEL_LABEL_X", CHANNEL_LABEL_X);

    let node = create_layer("radio_nav_layer");
    let prop = node.get_property("rect").unwrap();

    prop.set_default_expr(0, cc.compile("w - CHANNEL_LABEL_X - RADIO_SIZE").unwrap()).unwrap();

    prop.set_default_expr(1, cc.compile("h - BTN_COL_H - CHANNEL_LABEL_X - RADIO_SIZE").unwrap())
        .unwrap();

    prop.set_default_f32(2, WALLET_SQUARE).unwrap();
    prop.set_default_f32(3, WALLET_SQUARE).unwrap();

    node.set_property_bool(atom, Role::App, "is_visible", true).unwrap();
    node.set_property_u32(atom, Role::App, "z_index", 2).unwrap();
    node.set_property_u32(atom, Role::App, "priority", 1).unwrap();

    let menu =
        node.setup(|me| Layer::new(me, app.renderer.clone(), app.redraw_trigger.clone())).await;

    menu_layer.link(menu.clone());

    let visibility = mainbtn_layer.get_property("is_visible").unwrap();
    let subscription = visibility.subscribe_modify();

    let radio_layer = menu.clone();

    let task = app.ex.spawn(async move {
        loop {
            let visible = mainbtn_layer.get_property_bool("is_visible").unwrap();

            let atom = &mut PropertyAtomicGuard::none();

            radio_layer.set_property_bool(atom, Role::App, "is_visible", visible).unwrap();

            if subscription.receive().await.is_err() {
                break
            }
        }
    });

    app.tasks.lock().push(task);

    let node = create_vector_art("radio_icon");
    let prop = node.get_property("rect").unwrap();

    prop.set_default_expr(0, cc.compile("w - RADIO_SIZE / 2").unwrap()).unwrap();

    prop.set_default_f32(1, WALLET_SQUARE / 2.).unwrap();
    prop.set_default_f32(2, WALLET_SQUARE).unwrap();
    prop.set_default_f32(3, WALLET_SQUARE).unwrap();

    node.set_property_u32(atom, Role::App, "z_index", 3).unwrap();

    node.set_property_shape(
        atom,
        Role::App,
        "shape",
        radio_icon_shape(app.radio.playback_state().color()).scaled(WALLET_SQUARE * 0.33),
    )
    .unwrap();

    let icon =
        node.setup(|me| VectorArt::new(me, app.renderer.clone(), app.redraw_trigger.clone())).await;

    menu.link(icon.clone());

    let radio = app.radio.clone();

    let task = app.ex.spawn(async move {
        let mut previous = radio.playback_state();

        loop {
            let playback = radio.playback_state();

            if playback != previous {
                let atom = &mut PropertyAtomicGuard::none();

                icon.set_property_shape(
                    atom,
                    Role::App,
                    "shape",
                    radio_icon_shape(playback.color()).scaled(WALLET_SQUARE * 0.33),
                )
                .unwrap();

                previous = playback;
            }

            smol::Timer::after(std::time::Duration::from_millis(200)).await;
        }
    });

    app.tasks.lock().push(task);

    let node = create_button("radio_btn");

    node.set_property_bool(atom, Role::App, "is_active", true).unwrap();

    let prop = node.get_property("rect").unwrap();

    prop.set_default_expr(0, cc.compile("w - RADIO_SIZE").unwrap()).unwrap();

    prop.set_default_f32(1, 0.).unwrap();
    prop.set_default_f32(2, WALLET_SQUARE).unwrap();
    prop.set_default_f32(3, WALLET_SQUARE).unwrap();

    let (slot, receiver) = Slot::new("radio_clicked");

    node.register("click", slot).unwrap();

    let root = app.sg_root.clone();
    let redraw = app.redraw_trigger.clone();

    let task = app.ex.spawn(async move {
        while receiver.recv().await.is_ok() {
            let atom = &mut redraw.make_guard(gfxtag!("radio_click"));

            root.lookup_node("/window/content/radio_layer")
                .unwrap()
                .set_property_bool(atom, Role::App, "is_visible", true)
                .unwrap();

            root.lookup_node("/window/content/chat")
                .unwrap()
                .set_property_bool(atom, Role::App, "is_visible", false)
                .unwrap();
        }
    });

    app.tasks.lock().push(task);

    let node =
        node.setup(|me| Button::new(me, app.renderer.clone(), app.redraw_trigger.clone())).await;

    menu.link(node);
}

#[cfg(feature = "enable-plugin-radio")]
fn radio_icon_shape(color: [f32; 4]) -> VectorShape {
    let mut shape = VectorShape::new();

    shape_outline(
        &mut shape,
        &[[-0.76, -0.42], [-1., -0.85], [1., -0.85], [0.76, -0.42]],
        0.055,
        color,
    );

    shape_outline(&mut shape, &[[-0.4, 0.38], [0., 1.], [0.4, 0.38]], 0.055, color);

    shape_outline(
        &mut shape,
        &[[0., -0.015], [-0.29, 0.55], [0., 1.], [0.29, 0.55], [0., -0.015]],
        0.045,
        color,
    );

    for (from, to) in [
        ([-0.18, 0.33], [0.29, 0.55]),
        ([0.18, 0.33], [-0.29, 0.55]),
        ([-0.1, 0.16], [0.18, 0.33]),
        ([0.1, 0.16], [-0.18, 0.33]),
    ] {
        shape_line(&mut shape, from, to, 0.04, color);
    }

    let center_y = -0.12;

    let mut previous = [0.105, center_y];

    for step in 1..=24 {
        let angle = step as f32 * std::f32::consts::TAU / 24.;

        let point = [angle.cos() * 0.105, center_y + angle.sin() * 0.105];

        shape_line(&mut shape, previous, point, 0.045, color);

        previous = point;
    }

    for side in [-1., 1.] {
        for radius in [0.23, 0.39, 0.55, 0.71] {
            let mut previous = None;

            for step in 0..=12 {
                let angle =
                    -std::f32::consts::FRAC_PI_4 + step as f32 * std::f32::consts::FRAC_PI_2 / 12.;

                let point = [side * radius * angle.cos(), center_y + radius * angle.sin()];

                if let Some(from) = previous {
                    shape_line(&mut shape, from, point, 0.045, color);
                }

                previous = Some(point);
            }
        }
    }

    shape
}
