//! Flight deck: a single embedded illustration shared by the home screen and
//! landing sequence. No menu scene or additional world camera is needed.
mod outfit;
mod panorama;
mod universe;
use universe::Universe;

use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use egui::{Color32, Rect, RichText, Stroke, pos2, vec2};

use crate::data::{self, Difficulty};
use crate::{GameState, flow::WorldRequest, rng, save};

// data::SHIP_MODEL_NAMES[3] is the standard mining ship.
const STARTER_SHIP: usize = 3;
const CYAN: Color32 = Color32::from_rgb(101, 231, 230);
const INK: Color32 = Color32::from_rgb(7, 20, 35);
const PALE: Color32 = Color32::from_rgb(228, 245, 255);
const STEEL: Color32 = Color32::from_rgb(159, 188, 210);
const AMBER: Color32 = Color32::from_rgb(255, 187, 100);

#[derive(Resource, Default)]
pub(crate) struct Artwork {
    texture: Option<egui::TextureHandle>,
    attempted: bool,
}

#[derive(Resource)]
pub(crate) struct LoadError(pub String);

#[derive(Default, Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Page {
    #[default]
    Title,
    Planet,
    Pilot,
    Archive,
}

#[derive(Default)]
pub(crate) struct Menu {
    page: Page,
    universe: Universe,
    initial_ship: usize,
    draft: Option<WorldRequest>,
    seed: String,
    preview: panorama::Preview,
    filter: String,
    // Read once on entering the list, not at frame rate. The actual world
    // and character are only opened on confirmation in on_enter_loading.
    archive: Vec<(String, u32, String, bool)>,
    error: Option<String>,
    resume_sol: Option<String>,
}

impl Menu {
    fn read_archive(&mut self) {
        self.archive = save::world_summaries()
            .into_iter()
            .map(|(name, seed, key)| {
                let recorded = crate::voyage::reserved(&name);
                (name, seed, key, recorded)
            })
            .collect();
    }

    fn create(&mut self) {
        let draft = new_world(rand_seed());
        self.initial_ship = STARTER_SHIP;
        self.seed = draft.seed.to_string();
        self.draft = Some(draft);
        self.page = Page::Planet;
        self.error = None;
    }
}

fn rand_seed() -> u32 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u32)
        .unwrap_or(7777)
}

fn new_world(seed: u32) -> WorldRequest {
    let mut rng = rng::Rng::new(seed);
    let name = data::PLANET_NAME_POOL[rng.range(data::PLANET_NAME_POOL.len())];
    let suffix = data::GALAXY_SUFFIX[rng.range(data::GALAXY_SUFFIX.len())];
    WorldRequest {
        world_name: format!("{name}{suffix}"),
        char_name: save::free_character_name(),
        seed,
        biome: data::BIOMES[0].key.into(),
        difficulty: Difficulty::Normal,
        load: false,
        appearance: save::Appearance::random(seed),
    }
}

/// Uniform crop, centred vertically in widescreen; bias towards the planet
/// on tall displays. Zero-sized/minimised windows must not produce NaN UVs.
fn cover_uv(size: egui::Vec2) -> Rect {
    let ratio = (size.x.max(1.0) / size.y.max(1.0)) / 1.5;
    let w = ratio.min(1.0);
    let h = ratio.recip().min(1.0);
    Rect::from_min_size(pos2((1.0 - w) * 0.65, (1.0 - h) * 0.5), vec2(w, h))
}

fn decode_backdrop() -> Option<egui::ColorImage> {
    let img = Image::from_buffer(
        include_bytes!("../art/first_light.jpg"),
        ImageType::Extension("jpg"),
        CompressedImageFormats::empty(),
        true,
        ImageSampler::linear(),
        bevy::asset::RenderAssetUsages::MAIN_WORLD,
    )
    .ok()?;
    let size = [img.width() as usize, img.height() as usize];
    let bytes = img.data.as_deref()?;
    (bytes.len() == size[0] * size[1] * 4)
        .then(|| egui::ColorImage::from_rgba_unmultiplied(size, bytes))
}

fn backdrop(ctx: &egui::Context, art: &mut Artwork, dim: bool) -> egui::Ui {
    if !art.attempted {
        art.attempted = true;
        art.texture = decode_backdrop()
            .map(|image| ctx.load_texture("first_light", image, egui::TextureOptions::LINEAR));
    }
    let rect = ctx.viewport_rect();
    let ui = egui::Ui::new(
        ctx.clone(),
        "flight_deck".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(rect),
    );
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, INK);
    if let Some(texture) = &art.texture {
        painter.image(texture.id(), rect, cover_uv(rect.size()), Color32::WHITE);
    }
    if dim {
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(117));
    } else {
        // Preserve the bright rim of the planet, even on narrow windows.
        let mut shade = egui::Mesh::default();
        let extent = (rect.width() * 0.57).max(516.0).min(rect.width());
        let far_alpha = if rect.width() < 560.0 { 76 } else { 0 };
        for (fraction, alpha) in [(0.0, 178), (0.44, 134), (1.0, far_alpha)] {
            let x = rect.left() + fraction * extent;
            let ink = Color32::from_rgba_unmultiplied(3, 13, 32, alpha);
            shade.colored_vertex(pos2(x, rect.top()), ink);
            shade.colored_vertex(pos2(x, rect.bottom()), ink);
        }
        for i in [0, 2] {
            shade.add_triangle(i, i + 1, i + 2);
            shade.add_triangle(i + 1, i + 2, i + 3);
        }
        painter.add(egui::Shape::mesh(shade));
    }
    ui
}

fn action(ui: &mut egui::Ui, label: &str, width: f32, accent: Option<Color32>) -> bool {
    let (bg, fg, edge) = if let Some(tint) = accent {
        (tint, INK, tint.lerp_to_gamma(Color32::WHITE, 0.4))
    } else {
        (
            Color32::from_rgba_unmultiplied(12, 32, 52, 232),
            PALE,
            Color32::from_rgb(66, 105, 133),
        )
    };
    let full = width >= 206.0;
    let response = ui.add_sized(
        [width, if full { 47.0 } else { 40.0 }],
        egui::Button::new(RichText::new(label).size(16.0).strong().color(fg))
            .fill(bg)
            .stroke(Stroke::new(1.0, edge))
            .corner_radius(5),
    );
    if full {
        let painter = ui.painter();
        let icon = response.rect.left_center() + vec2(24.0, 0.0);
        let line = Stroke::new(1.7, fg);
        if accent.is_some() {
            painter.line_segment([icon - vec2(7.0, 0.0), icon + vec2(7.0, 0.0)], line);
            painter.line_segment([icon - vec2(0.0, 7.0), icon + vec2(0.0, 7.0)], line);
        } else {
            let folder = Rect::from_center_size(icon + vec2(0.0, 1.0), vec2(17.0, 11.0));
            painter.rect_stroke(folder, 1, line, egui::StrokeKind::Inside);
            painter.line_segment(
                [folder.min - vec2(0.0, 3.0), folder.min + vec2(7.0, -3.0)],
                line,
            );
        }
        let end = response.rect.right_center() - vec2(20.0, 0.0);
        for y in [-5.0, 5.0] {
            painter.line_segment([end - vec2(5.0, y), end], line);
        }
    }
    if response.hovered() || response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            6.0,
            Stroke::new(1.5, AMBER),
            egui::StrokeKind::Outside,
        );
    }
    response.clicked()
}

fn title(ui: &mut egui::Ui, menu: &mut Menu, exit: &mut MessageWriter<AppExit>) {
    let width = (ui.available_width() - 7.0).clamp(1.0, 396.0);
    let scale = (width / 352.0).min(1.0);
    let compact = ui.available_height() < 421.0;
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), egui::Sense::hover());
        let c = r.center();
        for i in 0..4 {
            let a = egui::Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_2);
            let b = egui::vec2(-a.y, a.x);
            ui.painter().add(egui::Shape::convex_polygon(
                vec![c + a * 15.0, c + a * 3.5 + b * 3.0, c + a * 3.5 - b * 3.0],
                CYAN,
                Stroke::NONE,
            ));
        }
        ui.painter().circle_filled(c, 2.4, AMBER);
        ui.label(
            RichText::new("星穹熔炉")
                .extra_letter_spacing(6.0)
                .color(CYAN)
                .size(20.0)
                .strong(),
        );
    });
    ui.label(
        RichText::new("STARFORGE")
            .size(if compact { 42.0 * scale } else { 53.0 * scale })
            .extra_letter_spacing(1.9 * scale)
            .strong()
            .color(PALE),
    );
    let button_width = width;
    if !compact {
        ui.add_space(4.);
    }
    universe::choose(ui, &mut menu.universe, button_width, compact);
    if !compact {
        ui.label(
            RichText::new(menu.universe.description())
                .size(14.)
                .color(PALE),
        );
        ui.add_space(4.);
    }
    if action(
        ui,
        menu.universe.new_game(),
        button_width,
        Some(menu.universe.accent()),
    ) {
        menu.create();
    }
    if action(ui, "继续游戏", button_width, None) {
        menu.read_archive();
        menu.filter.clear();
        menu.error = None;
        menu.page = Page::Archive;
    }
    if ui
        .add_sized(
            [button_width, 32.0],
            egui::Button::new(RichText::new("退出游戏").size(15.0).color(STEEL)).frame(false),
        )
        .clicked()
    {
        exit.write(AppExit::Success);
    }
}

fn heading(ui: &mut egui::Ui, step: &str, name: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(name).color(PALE).strong().size(25.0));
        ui.label(RichText::new(step).color(CYAN).size(13.0));
    });
    ui.separator();
}

fn planet(
    ui: &mut egui::Ui,
    draft: &mut WorldRequest,
    seed: &mut String,
    preview: &mut panorama::Preview,
) {
    heading(ui, "01   /   02", "选择着陆点");
    let width = (ui.available_width() - 92.0).clamp(96.0, 416.0);
    ui.horizontal(|ui| {
        ui.label("世界名称");
        ui.add(
            egui::TextEdit::singleline(&mut draft.world_name)
                .char_limit(64)
                .desired_width(width),
        );
    });
    ui.horizontal(|ui| {
        ui.label("世界种子");
        ui.add(
            egui::TextEdit::singleline(seed)
                .char_limit(10)
                .desired_width(width - 60.0),
        );
        if ui.button("随机").clicked() {
            *seed = rand_seed().to_string();
        }
    });
    ui.horizontal(|ui| {
        ui.label("着陆生态");
        egui::ComboBox::from_id_salt("start_biome")
            .selected_text(data::biome_by_key(&draft.biome).name)
            .width(width)
            .show_ui(ui, |ui| {
                for biome in data::BIOMES {
                    if ui
                        .selectable_label(draft.biome == biome.key, biome.name)
                        .clicked()
                    {
                        draft.biome = biome.key.into();
                    }
                }
            });
    });
    let biome = data::biome_by_key(&draft.biome);
    if let Ok(value) = seed.trim().parse() {
        preview.show(ui, biome, value);
    } else {
        ui.colored_label(AMBER, "输入 0 至 4294967295 的整数以预览地形");
    }
    ui.horizontal_wrapped(|ui| {
        let (hazard, color) = if biome.haz.is_some() {
            (biome.haz_name, AMBER)
        } else {
            ("环境稳定", CYAN)
        };
        ui.colored_label(color, hazard);
        ui.colored_label(
            STEEL,
            format!(
                "矿藏 ×{:.2}   /   {}",
                biome.ore_mul,
                if biome.lava {
                    "熔岩"
                } else if biome.dry {
                    "干旱"
                } else {
                    "有水源"
                }
            ),
        );
    });
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.label("生存难度");
        for diff in [
            Difficulty::Easy,
            Difficulty::Normal,
            Difficulty::Hard,
            Difficulty::Creative,
        ] {
            ui.selectable_value(&mut draft.difficulty, diff, diff.label());
        }
    });
    if draft.difficulty == Difficulty::Creative {
        ui.colored_label(STEEL, "自由建造，按 P 打开物品库。");
    } else {
        ui.colored_label(
            STEEL,
            format!("采集掉落 ×{:.0}", draft.difficulty.drop_mult()),
        );
    }
}

fn pilot(ui: &mut egui::Ui, draft: &mut WorldRequest) {
    heading(ui, "02   /   02", "整备探险服");
    ui.horizontal_wrapped(|ui| {
        ui.label("角色名");
        ui.add(
            egui::TextEdit::singleline(&mut draft.char_name)
                .desired_width(164.0)
                .char_limit(64),
        );
        if ui.button("随机外观").clicked() {
            draft.appearance = save::Appearance::random(rand_seed());
        }
    });
    if ui.available_width() >= 440.0 {
        ui.horizontal(|ui| {
            outfit::preview(ui, &draft.appearance, 7.0);
            ui.vertical(|ui| outfit::swatches(ui, &mut draft.appearance));
        });
    } else {
        outfit::preview(ui, &draft.appearance, 4.0);
        outfit::swatches(ui, &mut draft.appearance);
    }
}

fn warning(ui: &mut egui::Ui, error: &Option<String>) {
    if let Some(text) = error {
        ui.colored_label(AMBER, text);
    }
}

fn wizard(ui: &mut egui::Ui, menu: &mut Menu) -> Option<WorldRequest> {
    let draft = menu.draft.as_mut()?;
    let editing_planet = menu.page == Page::Planet;
    if editing_planet {
        let width = ui.available_width();
        universe::choose(ui, &mut menu.universe, width, true);
        match menu.universe {
            Universe::Sol => universe::departure(ui, draft, &mut menu.initial_ship),
            Universe::Pixel => planet(ui, draft, &mut menu.seed, &mut menu.preview),
        }
    } else {
        pilot(ui, draft);
    }
    warning(ui, &menu.error);
    ui.add_space(8.0);
    let mut submit = false;
    ui.horizontal_wrapped(|ui| {
        if action(ui, "返回", 87.0, None) {
            menu.page = if editing_planet {
                Page::Title
            } else {
                Page::Planet
            };
            menu.error = None;
        }
        let (label, width) = match menu.universe {
            Universe::Sol => ("从地球轨道出发", 166.),
            Universe::Pixel if editing_planet => ("下一步", 142.),
            Universe::Pixel => ("着陆", 142.),
        };
        submit = action(ui, label, width, Some(menu.universe.accent()));
    });
    if !submit {
        return None;
    }
    if let Err(error) = save::validate_new_name(&draft.world_name, false) {
        menu.error = Some(error.into());
        menu.page = Page::Planet;
        return None;
    }
    draft.world_name = draft.world_name.trim().into();
    if crate::voyage::reserved(&draft.world_name) {
        menu.error = Some("同名写实航程或备份已存在，请换一个世界名。".into());
        menu.page = Page::Planet;
        return None;
    }
    menu.error = None;
    if menu.universe == Universe::Pixel {
        let Ok(seed) = menu.seed.trim().parse::<u32>() else {
            menu.error = Some("种子应为 0 至 4294967295 的整数".into());
            return None;
        };
        draft.seed = seed;
        if editing_planet {
            menu.page = Page::Pilot;
            return None;
        }
    }
    if let Err(error) = save::validate_new_name(&draft.char_name, true) {
        menu.error = Some(error.into());
        return None;
    }
    draft.char_name = draft.char_name.trim().into();
    menu.draft.take()
}

fn archive(ui: &mut egui::Ui, menu: &mut Menu) -> Option<WorldRequest> {
    heading(ui, "航行档案", "继续游戏");
    ui.horizontal(|ui| {
        if ui.button("返回主页").clicked() {
            menu.page = Page::Title;
            menu.error = None;
        }
        if ui.button("刷新").clicked() {
            menu.read_archive();
            menu.error = None;
        }
    });
    warning(ui, &menu.error);
    if menu.archive.is_empty() {
        ui.colored_label(STEEL, "还没有存档，选择一个宇宙开始。");
        let width = ui.available_width();
        universe::choose(ui, &mut menu.universe, width, true);
        if action(
            ui,
            menu.universe.new_game(),
            196.,
            Some(menu.universe.accent()),
        ) {
            menu.create();
        }
    } else {
        ui.colored_label(
            STEEL,
            "首次从地球轨道出发，之后从存档位置继续。航行中按 O 可与朋友联机。",
        );
    }
    if menu.archive.len() > 1 {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut menu.filter)
                    .hint_text("搜索世界名或生态")
                    .char_limit(64),
            );
            if !menu.filter.is_empty() && ui.button("清除").clicked() {
                menu.filter.clear();
            }
        });
    } else {
        menu.filter.clear();
    }
    let mut matches = 0;
    for (name, seed, key, recorded) in &menu.archive {
        let filter = menu.filter.trim();
        if !name.contains(filter) && !data::biome_by_key(key).name.contains(filter) {
            continue;
        }
        matches += 1;
        ui.separator();
        ui.label(RichText::new(name).size(18.0).strong().color(PALE));
        let mut launch = false;
        ui.horizontal_wrapped(|ui| {
            launch = action(
                ui,
                "像素宇宙",
                102.,
                (menu.universe == Universe::Pixel).then_some(CYAN),
            );
            let label = if *recorded {
                "继续写实宇宙"
            } else {
                "开启写实宇宙"
            };
            if action(
                ui,
                label,
                136.,
                (menu.universe == Universe::Sol).then_some(AMBER),
            ) {
                menu.resume_sol = Some(name.clone());
            }
            ui.colored_label(
                STEEL,
                format!("{}   /   种子 {seed}", data::biome_by_key(key).name),
            );
        });
        if launch {
            return Some(WorldRequest {
                world_name: name.clone(),
                char_name: String::new(),
                seed: *seed,
                biome: key.clone(),
                difficulty: Difficulty::Normal,
                load: true,
                appearance: save::Appearance::random(*seed),
            });
        }
    }
    if matches == 0 && !menu.filter.trim().is_empty() {
        ui.colored_label(STEEL, "没有匹配的世界。试试更短的名称。");
    }
    None
}

pub(crate) fn menu_system(
    mut contexts: EguiContexts,
    mut state: Local<Menu>,
    mut commands: Commands,
    mut next: ResMut<NextState<GameState>>,
    mut artwork: ResMut<Artwork>,
    request: Option<Res<WorldRequest>>,
    failure: Option<Res<LoadError>>,
    mut exit: MessageWriter<AppExit>,
) {
    if request.is_some() {
        return;
    }
    let Ok(ctx) = contexts.ctx_mut() else { return };
    if !crate::ui::egui_fonts_ready(ctx) {
        return;
    }
    let menu = &mut *state;
    if let Some(error) = failure {
        menu.page = Page::Archive;
        menu.read_archive();
        menu.error = Some(format!("无法读取「{}」，已保留原存档。", error.0));
        commands.remove_resource::<LoadError>();
    }
    if !egui::Popup::is_any_open(ctx)
        && !ctx.egui_wants_keyboard_input()
        && ctx.input(|i| i.key_pressed(egui::Key::Escape))
    {
        menu.error = None;
        menu.page = if menu.page == Page::Pilot {
            Page::Planet
        } else {
            Page::Title
        };
    }
    let home = menu.page == Page::Title;
    let mut root = backdrop(ctx, &mut artwork, !home);
    let screen = root.max_rect();
    let panel = if home {
        let margin = (screen.width() * 0.085).clamp(16.0, 175.0);
        let origin = screen.min + vec2(margin, ((screen.height() - 427.0) * 0.42).max(10.0));
        Rect::from_min_size(
            origin,
            vec2(
                (screen.width() - margin * 2.0).clamp(1.0, 410.0),
                (screen.bottom() - origin.y - 10.0).max(1.0),
            ),
        )
    } else {
        let size = vec2(
            (screen.width() - 24.0).clamp(1.0, 568.0),
            (screen.height() - 24.0).clamp(1.0, 616.0),
        );
        let r = Rect::from_center_size(screen.center(), size);
        root.painter()
            .rect_filled(r, 10.0, Color32::from_rgba_unmultiplied(7, 20, 35, 246));
        root.painter().rect_stroke(
            r,
            10.0,
            Stroke::new(1.0, Color32::from_rgb(58, 103, 131)),
            egui::StrokeKind::Inside,
        );
        r.shrink((size.x.min(size.y) * 0.05).min(24.0))
    };
    let mut content = root.new_child(egui::UiBuilder::new().id_salt("menu_page").max_rect(panel));
    crate::ui::panel_style(&mut content);
    content.spacing_mut().item_spacing = vec2(9.0, if home { 10.0 } else { 8.0 });
    content.visuals_mut().override_text_color = Some(PALE);
    let request = egui::ScrollArea::vertical()
        .id_salt(menu.page)
        .auto_shrink([false, false])
        .show(&mut content, |ui| {
            ui.add_space(3.0);
            match menu.page {
                Page::Title => {
                    title(ui, menu, &mut exit);
                    None
                }
                Page::Planet | Page::Pilot => wizard(ui, menu),
                Page::Archive => archive(ui, menu),
            }
        })
        .inner;
    if let Some(name) = menu.resume_sol.take() {
        if crate::voyage::reserved(&name) && !crate::voyage::has_record(&name) {
            menu.error = Some(
                "只找到航程备份。请在 saves/voyage 中将对应的 .bak 复制为同名 .json 后继续。"
                    .into(),
            );
        } else if crate::voyage::resume(&mut commands, &name) {
            *menu = default();
        } else {
            menu.error = Some("无法读取写实航程档案或返航坐标，已保留原档。".into());
        }
    } else if let Some(request) = request {
        if !request.load && menu.universe == Universe::Sol {
            if let Err(reason) = crate::voyage::start(&mut commands, &request, menu.initial_ship) {
                menu.draft = Some(request);
                menu.error = Some(reason);
                return;
            }
        } else {
            commands.insert_resource(request);
            next.set(GameState::Loading);
        }
        *menu = default();
    }
}

pub(crate) fn loading_screen(
    ctx: &egui::Context,
    artwork: &mut Artwork,
    name: &str,
    biome: &str,
    ready: usize,
    total: usize,
) {
    let mut root = backdrop(ctx, artwork, true);
    let screen = root.max_rect();
    let width = (screen.width() - 48.0).clamp(1.0, 490.0);
    let bounds = Rect::from_center_size(
        screen.center(),
        vec2(width, if width < 325.0 { 184.0 } else { 158.0 }),
    );
    root.painter().rect_filled(
        bounds.expand(15.0),
        9.0,
        Color32::from_rgba_unmultiplied(7, 20, 35, 240),
    );
    let mut ui = root.new_child(egui::UiBuilder::new().max_rect(bounds));
    ui.label(
        RichText::new(format!("着陆准备   /   {biome}"))
            .size(14.0)
            .color(CYAN),
    );
    ui.add(egui::Label::new(RichText::new(name).size(24.0).strong().color(PALE)).truncate());
    ui.add_space(9.0);
    let progress = (ready as f32 / total.max(1) as f32).clamp(0.0, 1.0);
    ui.add(
        egui::ProgressBar::new(progress)
            .desired_width(width)
            .fill(CYAN),
    );
    ui.horizontal_wrapped(|ui| {
        if ready == total {
            ui.spinner();
            ui.colored_label(CYAN, "正在准备地形、光照与阴影…");
        } else {
            ui.colored_label(STEEL, format!("着陆区块   {ready} / {total}"));
            ui.colored_label(CYAN, format!("{:.0}%", (progress * 100.0).floor()));
        }
    });
    ui.add_space(6.0);
    ui.colored_label(
        PALE,
        "C 扫描矿藏，Y 切换追踪。按 0 选择激光，长按左键开采。",
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_preserves_image_aspect_and_bounds() {
        for size in [
            vec2(1280.0, 720.0),
            vec2(800.0, 1200.0),
            vec2(3440.0, 1440.0),
            vec2(0.0, 0.0),
        ] {
            let uv = cover_uv(size);
            assert!(uv.min.x >= 0.0 && uv.min.y >= 0.0 && uv.max.x <= 1.0 && uv.max.y <= 1.0);
            assert!((uv.aspect_ratio() * 1.5 - size.x.max(1.0) / size.y.max(1.0)).abs() < 1e-5);
        }
    }

    #[test]
    fn embedded_art_is_decodable_rgba() {
        assert_eq!(decode_backdrop().unwrap().size, [1536, 1024]);
    }
}
