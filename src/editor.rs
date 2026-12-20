use crate::accessibility::key_step;
use crate::cabinet::{self, Mic, Speaker};
use crate::filters::Coefficients;
use crate::ir::response_frequency;
use crate::loader::{Loader, Status};
use crate::update_check::{self, Notice, Updates};
use crate::{CabinetParam, IrLoader, IrLoaderParams, MicParam, Task};
use egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, Vec2};
use nice_plug::{context::gui::GuiContext, editor::dpi::LogicalSize, prelude::*};
use nice_plug_egui::{
    create_egui_editor, resizable_window::ResizableWindow, EguiEditor, EguiEditorState,
    EguiNiceSettings, NiceEguiApp, RepaintNotifier,
};
use std::f32::consts::PI;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const BACKGROUND: Color32 = Color32::from_rgb(18, 22, 28);
const PANEL: Color32 = Color32::from_rgb(27, 34, 43);
const GRAPH: Color32 = Color32::from_rgb(13, 17, 23);
const GRID: Color32 = Color32::from_rgb(44, 53, 66);
const FAINT_GRID: Color32 = Color32::from_rgb(28, 35, 45);
const LABEL: Color32 = Color32::from_rgb(130, 142, 158);
const TEXT: Color32 = Color32::from_gray(220);
const ACCENT: Color32 = Color32::from_rgb(72, 176, 235);
const WARM: Color32 = Color32::from_rgb(240, 130, 70);
const DIM: Color32 = Color32::from_gray(136);
/// The state of a pass or fail: a warm colour for "couldn't load it" and new versions.
const NEGATIVE: Color32 = WARM;

const WINDOW_SIZE: LogicalSize<f32> = LogicalSize::new(880.0, 540.0);
const MIN_SIZE: LogicalSize<f32> = LogicalSize::new(800.0, 500.0);

pub type Editor = EguiEditor<IrLoaderEditor>;

pub fn default_state() -> Arc<EguiEditorState> {
    EguiEditorState::from_size(WINDOW_SIZE, 1.0)
}

pub fn create(
    editor_state: Arc<EguiEditorState>,
    params: Arc<IrLoaderParams>,
    loader: Arc<Loader>,
    executor: AsyncExecutor<IrLoader>,
) -> Option<Editor> {
    create_egui_editor(
        editor_state,
        RepaintNotifier::new(),
        EguiNiceSettings::new().with_resize_hint(ResizeHint::resizable().with_min_logical_size(MIN_SIZE)),
        IrLoaderEditor {
            params,
            loader,
            executor,
            gui: None,
            picked: Arc::new(Mutex::new(None)),
            dialog_open: Arc::new(AtomicBool::new(false)),
            updates: Mutex::new(Updates::new()),
        },
    )
}

pub struct IrLoaderEditor {
    params: Arc<IrLoaderParams>,
    loader: Arc<Loader>,
    executor: AsyncExecutor<IrLoader>,
    /// Only set while the window is open.
    gui: Option<GuiContext>,
    /// The file the dialog returned, picked up on the next frame.
    picked: Arc<Mutex<Option<PathBuf>>>,
    dialog_open: Arc<AtomicBool>,
    /// The opt-in update check (ADR 0012). Only the editor's thread uses it.
    updates: Mutex<Updates>,
}

impl IrLoaderEditor {
    fn current_path(&self) -> String {
        self.params.ir_path.lock().map(|p| p.clone()).unwrap_or_default()
    }

    /// Saves the path in the plugin's state and loads it on the background thread.
    fn load(&self, path: String) {
        if let Ok(mut p) = self.params.ir_path.lock() {
            *p = path;
        }
        let executor = &self.executor;
        self.loader.request(|| executor.execute_background(Task::Load));
    }

    /// Opens the file dialog. It blocks, so on Windows and Linux it runs on its own thread and
    /// the host stays responsive. macOS only allows dialogs on the main thread, which is where
    /// the editor runs there.
    fn open_dialog(&self) {
        if self.dialog_open.swap(true, Ordering::AcqRel) {
            return;
        }
        let current = self.current_path();
        let folder = Path::new(&current).parent().filter(|p| p.is_dir()).map(Path::to_owned);
        let picked = self.picked.clone();
        let open = self.dialog_open.clone();
        let pick = move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Load an impulse response")
                .add_filter("WAV impulse responses", &["wav", "wave", "WAV"]);
            if let Some(folder) = folder {
                dialog = dialog.set_directory(folder);
            }
            if let Some(path) = dialog.pick_file() {
                if let Ok(mut p) = picked.lock() {
                    *p = Some(path);
                }
            }
            open.store(false, Ordering::Release);
        };
        if cfg!(target_os = "macos") {
            pick();
        } else {
            std::thread::spawn(pick);
        }
    }

    /// Loads the previous or next WAV file in the same folder, wrapping around.
    fn step(&self, direction: isize) {
        let current = PathBuf::from(self.current_path());
        let Some(folder) = current.parent() else { return };
        let Ok(entries) = std::fs::read_dir(folder) else { return };
        let mut files: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_file() && is_wav(p))
            .collect();
        if files.is_empty() {
            return;
        }
        files.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
        let n = files.len() as isize;
        let next = match files.iter().position(|p| *p == current) {
            Some(i) => (i as isize + direction).rem_euclid(n),
            None => 0,
        };
        self.load(files[next as usize].to_string_lossy().into_owned());
    }
}

fn is_wav(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav") || e.eq_ignore_ascii_case("wave"))
}

impl NiceEguiApp for IrLoaderEditor {
    fn build(
        &mut self,
        ctx: egui::Context,
        gui: GuiContext,
        _frame: &mut nice_plug_egui::Frame,
    ) -> Result<(), nice_plug_egui::baseview::HandlerError> {
        let mut style = (*ctx.global_style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = BACKGROUND;
        style.visuals.selection.bg_fill = ACCENT.gamma_multiply(0.6);
        ctx.set_global_style(style);
        self.gui = Some(gui);
        // Only does anything if the player has turned the update check on (ADR 0012).
        if let Ok(mut updates) = self.updates.lock() {
            updates.start();
        }
        Ok(())
    }

    fn editor_closed(&mut self) {
        self.gui = None;
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut nice_plug_egui::Frame) {
        let Some(gui) = self.gui.clone() else {
            return;
        };
        let setter = &gui.param_setter();
        ui.ctx().request_repaint();
        // Free the engine the audio thread last replaced.
        self.loader.mailbox.collect();
        if let Some(path) = self.picked.lock().ok().and_then(|mut p| p.take()) {
            self.load(path.to_string_lossy().into_owned());
        }
        let status = self.loader.status.lock().map(|s| s.clone()).unwrap_or_default();
        let params = self.params.clone();
        let sample_rate = self.loader.sample_rate.load(Ordering::Relaxed);

        ResizableWindow::new("resize")
            .min_size(Vec2::new(MIN_SIZE.width, MIN_SIZE.height))
            .show(ui, |ui| {
                egui::Frame::default().inner_margin(10.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("OPEN IR LOADER").size(17.0).strong().color(Color32::from_gray(225)));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new("zero latency").color(LABEL)).on_hover_text(
                                "The start of the response is convolved directly and the rest by FFT, so nothing is delayed",
                            );
                            if let Ok(mut updates) = self.updates.lock() {
                                update_menu(ui, &mut updates);
                            }
                        });
                    });
                    ui.add_space(6.0);

                    let full = ui.available_rect_before_wrap();
                    ui.allocate_rect(full, Sense::hover());
                    let gap = 10.0;
                    let file_rect = Rect::from_min_size(full.min, Vec2::new(full.width(), 58.0));
                    let bottom = Rect::from_min_max(Pos2::new(full.left(), full.bottom() - 150.0), full.max);
                    let middle = Rect::from_min_max(
                        Pos2::new(full.left(), file_rect.bottom() + gap),
                        Pos2::new(full.right(), bottom.top() - gap),
                    );
                    let wave_rect = Rect::from_min_max(middle.min, Pos2::new(middle.center().x - gap / 2.0, middle.bottom()));
                    let response_rect = Rect::from_min_max(Pos2::new(middle.center().x + gap / 2.0, middle.top()), middle.max);
                    let switch_rect = Rect::from_min_max(Pos2::new(bottom.right() - 150.0, bottom.top()), bottom.max);
                    let normalize_rect = Rect::from_min_max(switch_rect.min, Pos2::new(switch_rect.right(), switch_rect.top() + 66.0));
                    let cabinet_rect = Rect::from_min_max(Pos2::new(switch_rect.left(), normalize_rect.bottom() + gap / 2.0), switch_rect.max);
                    let knobs_rect = Rect::from_min_max(bottom.min, Pos2::new(switch_rect.left() - gap, bottom.bottom()));

                    self.file_bar(ui, file_rect, &status);
                    waveform(ui, wave_rect, &params, &status);
                    response(ui, response_rect, &params, &status, sample_rate);
                    knobs(ui, setter, knobs_rect, &params);
                    normalize_switch(ui, setter, normalize_rect, &params);
                    cabinet_controls(ui, setter, cabinet_rect, &params);
                });
            });
    }
}

impl IrLoaderEditor {
    /// The buttons to load, step through and clear, and the file's name and details.
    fn file_bar(&self, ui: &mut egui::Ui, rect: Rect, status: &Status) {
        ui.painter().rect_filled(rect, 6.0, PANEL);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(12.0, 10.0))));
        let ui = &mut child;
        let loaded = !self.current_path().is_empty();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let dialog_open = self.dialog_open.load(Ordering::Acquire);
            if ui
                .add_enabled(!dialog_open, egui::Button::new(RichText::new("Load IR…").size(14.0)).min_size(Vec2::new(92.0, 30.0)))
                .on_hover_text("Choose a WAV file: a cabinet, a room or a short reverb")
                .clicked()
            {
                self.open_dialog();
            }
            if ui.add_enabled(loaded, egui::Button::new("◀").min_size(Vec2::new(30.0, 30.0))).on_hover_text("The previous WAV file in this folder").clicked() {
                self.step(-1);
            }
            if ui.add_enabled(loaded, egui::Button::new("▶").min_size(Vec2::new(30.0, 30.0))).on_hover_text("The next WAV file in this folder").clicked() {
                self.step(1);
            }
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if status.name.is_empty() {
                    ui.label(RichText::new("No impulse response loaded").size(15.0).color(LABEL));
                    ui.label(RichText::new("Load one, or pick a built-in cabinet. Otherwise the sound passes through").color(DIM));
                    return;
                }
                ui.label(RichText::new(&status.name).size(15.0).color(TEXT)).on_hover_text(self.current_path());
                match &status.error {
                    Some(error) => {
                        ui.label(RichText::new(format!("Couldn't load it: {error}")).color(WARM));
                    }
                    None => {
                        ui.label(RichText::new(details(status)).color(LABEL));
                    }
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled(loaded, egui::Button::new("Clear").min_size(Vec2::new(60.0, 30.0))).on_hover_text("Unload the response, so the sound passes through").clicked() {
                    self.load(String::new());
                }
            });
        });
    }
}

/// "Stereo · 44.1 kHz · 512 ms, using 200 ms".
fn details(status: &Status) -> String {
    let channels = if status.file_channels > 1 { "Stereo" } else { "Mono" };
    let rate = status.file_sample_rate / 1000.0;
    let rate = if rate.fract() == 0.0 { format!("{rate:.0} kHz") } else { format!("{rate:.1} kHz") };
    let more = if status.file_truncated { "+" } else { "" };
    format!(
        "{channels} · {rate} · {}{more}, using {}",
        duration(status.file_seconds),
        duration(status.used_seconds)
    )
}

fn duration(seconds: f32) -> String {
    if seconds >= 1.0 {
        format!("{seconds:.2} s")
    } else {
        format!("{:.0} ms", seconds * 1000.0)
    }
}

fn panel_title(painter: &egui::Painter, rect: Rect, title: &str) {
    painter.text(rect.left_top() + Vec2::new(12.0, 10.0), Align2::LEFT_TOP, title, FontId::proportional(12.0), LABEL);
}

/// The response's envelope in dB, with the part Start and Length leave out dimmed.
fn waveform(ui: &mut egui::Ui, rect: Rect, params: &IrLoaderParams, status: &Status) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, GRAPH);
    panel_title(&painter, rect, "WAVEFORM");
    let plot = Rect::from_min_max(rect.min + Vec2::new(12.0, 30.0), rect.max - Vec2::new(12.0, 26.0));
    painter.line_segment([Pos2::new(plot.left(), plot.center().y), Pos2::new(plot.right(), plot.center().y)], Stroke::new(1.0, FAINT_GRID));
    if status.peaks.is_empty() || status.file_seconds <= 0.0 {
        return;
    }
    let file = status.file_seconds;
    let start = (params.start.value() / 1000.0).min(file);
    let end = (start + params.length.value() / 1000.0).min(file);
    let peak = status.peaks.iter().fold(1e-9f32, |m, &v| m.max(v));
    // Show up to where the response fades below the display's floor, or the end marker if
    // that's later, rather than a long silent tail.
    let n = status.peaks.len();
    let audible = status.peaks.iter().rposition(|&p| p > peak * 1e-3).map_or(n, |i| i + 1);
    let total = (file * audible as f32 / n as f32 * 1.15).max(end * 1.05).min(file);
    let x_of = |t: f32| plot.left() + plot.width() * t / total;
    let half = plot.height() / 2.0;
    // One bar per pixel column, the loudest peak within it.
    let columns = plot.width().max(1.0) as usize;
    for col in 0..columns {
        let (t0, t1) = (col as f32 / columns as f32 * total, (col + 1) as f32 / columns as f32 * total);
        let i0 = ((t0 / file * n as f32) as usize).min(n - 1);
        let i1 = ((t1 / file * n as f32).ceil() as usize).clamp(i0 + 1, n);
        let p = status.peaks[i0..i1].iter().fold(0.0f32, |m, &v| m.max(v));
        let db = 20.0 * (p / peak).max(1e-6).log10();
        let height = ((db + 60.0) / 60.0).clamp(0.0, 1.0) * half;
        if height <= 0.0 {
            continue;
        }
        let t = (t0 + t1) / 2.0;
        let color = if t >= start && t <= end { ACCENT } else { DIM.gamma_multiply(0.7) };
        let x = plot.left() + col as f32;
        painter.rect_filled(
            Rect::from_x_y_ranges(x..=x + 1.0, plot.center().y - height..=plot.center().y + height),
            0.0,
            color,
        );
    }
    for (t, label) in [(start, "start"), (end, "end")] {
        let x = x_of(t);
        painter.line_segment([Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())], Stroke::new(1.0, WARM.gamma_multiply(0.8)));
        // A tag on a dark background, so it reads over the waveform.
        let galley = painter.layout_no_wrap(label.to_owned(), FontId::proportional(11.0), WARM);
        let size = galley.size() + Vec2::new(8.0, 2.0);
        let left = if label == "start" { x } else { x - size.x };
        let tag = Rect::from_min_size(Pos2::new(left, plot.top()), size);
        painter.rect_filled(tag, 2.0, GRAPH);
        painter.galley(tag.min + Vec2::new(4.0, 1.0), galley, WARM);
    }
    let y = rect.bottom() - 14.0;
    painter.text(Pos2::new(plot.left(), y), Align2::LEFT_CENTER, "0", FontId::proportional(11.0), DIM);
    painter.text(Pos2::new(plot.right(), y), Align2::RIGHT_CENTER, duration(total), FontId::proportional(11.0), DIM);
    painter.text(rect.right_top() + Vec2::new(-12.0, 10.0), Align2::RIGHT_TOP, "dB scale", FontId::proportional(11.0), DIM);
}

/// The response's frequency response with Low cut and High cut applied, relative to its peak.
fn response(ui: &mut egui::Ui, rect: Rect, params: &IrLoaderParams, status: &Status, sample_rate: f32) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, GRAPH);
    panel_title(&painter, rect, "FREQUENCY RESPONSE");
    let plot = Rect::from_min_max(rect.min + Vec2::new(36.0, 30.0), rect.max - Vec2::new(12.0, 26.0));
    let (top_db, bottom_db) = (6.0, -42.0);
    let y_of = |db: f32| plot.top() + (top_db - db.clamp(bottom_db, top_db)) / (top_db - bottom_db) * plot.height();
    let x_of = |hz: f32| plot.left() + plot.width() * (hz / 20.0).ln() / (1000.0f32).ln();
    for db in [0.0f32, -12.0, -24.0, -36.0] {
        let y = y_of(db);
        painter.line_segment([Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)], Stroke::new(1.0, if db == 0.0 { GRID } else { FAINT_GRID }));
        painter.text(Pos2::new(plot.left() - 6.0, y), Align2::RIGHT_CENTER, format!("{db:.0}"), FontId::proportional(10.0), DIM);
    }
    for (hz, label) in [(50.0, ""), (100.0, "100"), (200.0, ""), (500.0, ""), (1000.0, "1k"), (2000.0, ""), (5000.0, ""), (10_000.0, "10k")] {
        let x = x_of(hz);
        painter.line_segment([Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())], Stroke::new(1.0, if label.is_empty() { FAINT_GRID } else { GRID }));
        if !label.is_empty() {
            painter.text(Pos2::new(x, rect.bottom() - 14.0), Align2::CENTER_CENTER, label, FontId::proportional(11.0), DIM);
        }
    }

    let low = Coefficients::low_cut(params.low_cut.value(), sample_rate);
    let high = Coefficients::high_cut(params.high_cut.value(), sample_rate);
    let n = status.response.len();
    let filters = |hz: f32| low.gain_db(hz, sample_rate) + high.gain_db(hz, sample_rate);
    // The curve: the loaded response relative to its peak, or else the built-in cabinet if one is
    // chosen (it plays only with no response loaded). With neither, the filters are shown alone.
    let points: Vec<Pos2> = if n >= 2 {
        let reference = status.response.iter().fold(-200.0f32, |m, &v| m.max(v));
        (0..n)
            .map(|i| {
                let hz = response_frequency(i, n);
                Pos2::new(x_of(hz), y_of(status.response[i] - reference + filters(hz)))
            })
            .collect()
    } else if let Some((speaker, mic)) = cabinet_choice(params) {
        const POINTS: usize = 96;
        (0..POINTS)
            .map(|i| {
                let hz = response_frequency(i, POINTS);
                Pos2::new(x_of(hz), y_of(cabinet::response_db(speaker, mic, hz) + filters(hz)))
            })
            .collect()
    } else {
        return;
    };
    let n = points.len();
    let mut fill = Vec::with_capacity(n * 2);
    for p in &points {
        fill.push(Pos2::new(p.x, plot.bottom()));
        fill.push(*p);
    }
    for pair in fill.chunks(2).collect::<Vec<_>>().windows(2) {
        let quad = vec![pair[0][0], pair[0][1], pair[1][1], pair[1][0]];
        painter.add(Shape::convex_polygon(quad, ACCENT.gamma_multiply(0.12), Stroke::NONE));
    }
    painter.add(Shape::line(points, Stroke::new(2.0, ACCENT)));
    // Where the filters are, when they're on.
    for (on, hz) in [(params.low_cut.value() > crate::filters::LOW_CUT_MIN_HZ, params.low_cut.value()), (params.high_cut.value() < crate::filters::HIGH_CUT_MAX_HZ, params.high_cut.value())] {
        if on {
            let x = x_of(hz);
            painter.line_segment([Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())], Stroke::new(1.0, WARM.gamma_multiply(0.6)));
        }
    }
    painter.text(rect.right_top() + Vec2::new(-12.0, 10.0), Align2::RIGHT_TOP, "dB, from the peak", FontId::proportional(11.0), DIM);
}

fn set<P: Param>(setter: &ParamSetter, param: &P, value: P::Plain) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, value);
    setter.end_set_parameter(param);
}

fn knobs(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, params: &IrLoaderParams) {
    ui.painter().rect_filled(rect, 6.0, PANEL);
    let knobs: [(&FloatParam, &str, &str); 6] = [
        (&params.start, "START", "Skips the start of the response, such as silence before it"),
        (&params.length, "LENGTH", "How much of the response to keep. Shorter is tighter and lighter on the CPU"),
        (&params.low_cut, "LOW CUT", "Takes the lows out of the convolved sound, 12 dB per octave"),
        (&params.high_cut, "HIGH CUT", "Takes the highs out of the convolved sound, 12 dB per octave"),
        (&params.mix, "MIX", "The convolved sound against the original"),
        (&params.output, "OUTPUT", "The level after everything else"),
    ];
    let cell = rect.width() / knobs.len() as f32;
    for (i, (param, label, hover)) in knobs.into_iter().enumerate() {
        // Centred vertically in the panel: the knob and its two lines of text.
        let top = rect.top() + ((rect.height() - 66.0) / 2.0).max(8.0);
        let area = Rect::from_min_size(Pos2::new(rect.left() + cell * i as f32, top), Vec2::new(cell, rect.height() - 16.0));
        knob(ui, setter, param, label, hover, area);
    }
}

fn normalize_switch(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, params: &IrLoaderParams) {
    ui.painter().rect_filled(rect, 6.0, PANEL);
    let hover = "Scales the response so noise comes out at the level it went in. Off plays the file at its own level, which may be much louder";
    ui.painter().text(rect.center_top() + Vec2::new(0.0, 16.0), Align2::CENTER_CENTER, "NORMALIZE", FontId::proportional(13.0), Color32::from_gray(225));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(rect.center() + Vec2::new(0.0, 10.0), Vec2::new(124.0, 28.0))));
    child.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let on = params.normalize.value();
        for (text, value) in [("ON", true), ("OFF", false)] {
            if ui.add_sized([60.0, 26.0], egui::Button::selectable(on == value, text)).on_hover_text(hover).clicked() && on != value {
                set(setter, &params.normalize, value);
            }
        }
    });
}

/// A knob with its name and value under it. Drag up and down to turn it (hold Shift for fine
/// steps), double-click to reset it. With the keyboard, the arrow keys and Page Up and Down turn
/// it once it has focus, and the focus stays on it (ADR 0015).
fn knob(ui: &mut egui::Ui, setter: &ParamSetter, param: &FloatParam, label: &str, hover: &str, area: Rect) {
    let size = 44.0;
    let knob_rect = Rect::from_center_size(Pos2::new(area.center().x, area.top() + size / 2.0), Vec2::splat(size));
    let id = ui.scope_id().with(label);
    let response = ui.interact(knob_rect, id, Sense::click_and_drag()).on_hover_text(hover);

    if response.double_clicked() {
        set(setter, param, param.default_plain_value());
    } else if response.drag_started() {
        setter.begin_set_parameter(param);
        let start = param.unmodulated_normalized_value();
        ui.data_mut(|d| d.insert_temp(id, start));
    } else if response.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let delta = -response.drag_delta().y / if fine { 1000.0 } else { 200.0 };
        let normalized = ui.data_mut(|d| {
            let value = d.get_temp_mut_or(id, param.unmodulated_normalized_value());
            *value = (*value + delta).clamp(0.0, 1.0);
            *value
        });
        setter.set_parameter_normalized(param, normalized);
    }
    if response.drag_stopped() {
        setter.end_set_parameter(param);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, format!("{label}: {param}")));
    // With focus, the arrow keys turn the knob. The filter keeps egui from moving the focus with
    // the same arrows (ADR 0015).
    if response.has_focus() {
        let arrows = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, arrows));
        let step = key_step(ui);
        if step != 0.0 {
            setter.begin_set_parameter(param);
            setter.set_parameter_normalized(param, (param.unmodulated_normalized_value() + step).clamp(0.0, 1.0));
            setter.end_set_parameter(param);
        }
    }

    let painter = ui.painter();
    let centre = knob_rect.center();
    let radius = size / 2.0 - 3.0;
    let (start, sweep) = (0.75 * PI, 1.5 * PI);
    let arc = |from: f32, to: f32| -> Vec<Pos2> {
        (0..=32).map(|i| centre + Vec2::angled(start + sweep * (from + (to - from) * i as f32 / 32.0)) * radius).collect()
    };
    let value = param.unmodulated_normalized_value();
    // Output fills from 0 dB, the others from their minimum.
    let unity = param.preview_normalized(1.0);
    let origin = if label == "OUTPUT" { unity } else { 0.0 };
    painter.add(Shape::line(arc(0.0, 1.0), Stroke::new(4.0, GRID)));
    painter.add(Shape::line(arc(origin.min(value), origin.max(value)), Stroke::new(4.0, ACCENT)));
    let hovered = response.hovered() || response.dragged();
    painter.circle_filled(centre, radius - 6.0, Color32::from_gray(if hovered { 70 } else { 55 }));
    if response.has_focus() {
        painter.circle_stroke(centre, radius + 3.0, Stroke::new(2.0, TEXT));
    }
    let angle = start + sweep * value;
    painter.line_segment(
        [centre + Vec2::angled(angle) * (radius - 14.0), centre + Vec2::angled(angle) * (radius - 7.0)],
        Stroke::new(3.0, Color32::WHITE),
    );
    painter.text(Pos2::new(area.center().x, knob_rect.bottom() + 6.0), Align2::CENTER_TOP, label, FontId::proportional(13.0), Color32::from_gray(225));
    painter.text(Pos2::new(area.center().x, knob_rect.bottom() + 23.0), Align2::CENTER_TOP, param.to_string(), FontId::proportional(12.0), LABEL);
}

/// The built-in cabinet the parameters choose, or none.
fn cabinet_choice(params: &IrLoaderParams) -> Option<(Speaker, Mic)> {
    let speaker = match params.cabinet.value() {
        CabinetParam::Off => return None,
        CabinetParam::OneTwelve => Speaker::OneTwelve,
        CabinetParam::TwoTwelve => Speaker::TwoTwelve,
        CabinetParam::FourTwelve => Speaker::FourTwelve,
        CabinetParam::FourTen => Speaker::FourTen,
    };
    let mic = match params.cabinet_mic.value() {
        MicParam::Centre => Mic::Centre,
        MicParam::Edge => Mic::Edge,
    };
    Some((speaker, mic))
}

const CABINETS: [(CabinetParam, &str); 5] = [
    (CabinetParam::Off, "Off"),
    (CabinetParam::OneTwelve, "1x12 combo"),
    (CabinetParam::TwoTwelve, "2x12"),
    (CabinetParam::FourTwelve, "4x12"),
    (CabinetParam::FourTen, "4x10 bass"),
];

/// The built-in cabinet's speaker and mic, under the knobs' column. It plays only when no response
/// is loaded (ADR 0016).
fn cabinet_controls(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, params: &IrLoaderParams) {
    ui.painter().rect_filled(rect, 6.0, PANEL);
    ui.painter().text(
        rect.center_top() + Vec2::new(0.0, 14.0),
        Align2::CENTER_CENTER,
        "BUILT-IN CAB",
        FontId::proportional(13.0),
        Color32::from_gray(225),
    );
    let inner = Rect::from_min_max(rect.min + Vec2::new(10.0, 30.0), rect.max - Vec2::new(10.0, 8.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    child.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let current = params.cabinet.value();
        let hover = "Plays when no impulse response is loaded, so the sound is shaped with no file. Off passes it straight through";
        egui::ComboBox::from_id_salt("built-in-cabinet")
            .width(inner.width())
            .selected_text(CABINETS.iter().find(|(c, _)| *c == current).map_or("Off", |(_, name)| name))
            .show_ui(ui, |ui| {
                for (value, name) in CABINETS {
                    if ui.selectable_label(current == value, name).clicked() && current != value {
                        set(setter, &params.cabinet, value);
                    }
                }
            })
            .response
            .on_hover_text(hover);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let mic = params.cabinet_mic.value();
            let half = (inner.width() - 4.0) / 2.0;
            for (value, text, hover) in [
                (MicParam::Centre, "CENTRE", "The mic on the cone's axis and close: fuller low end"),
                (MicParam::Edge, "EDGE", "The mic off the cone's edge: thinner, with the top rolled off"),
            ] {
                if ui.add_sized([half, 22.0], egui::Button::selectable(mic == value, text)).on_hover_text(hover).clicked() && mic != value {
                    set(setter, &params.cabinet_mic, value);
                }
            }
        });
    });
}

/// The header's update menu (ADR 0012): the notice when a newer release is out, and the opt-in
/// setting. The text says what is sent. Nothing is downloaded or installed.
fn update_menu(ui: &mut egui::Ui, updates: &mut Updates) {
    let notice: Option<Notice> = updates.visible();
    let label = match &notice {
        Some(_) => RichText::new("New version").color(NEGATIVE).strong(),
        None => RichText::new("Updates"),
    };
    egui::ComboBox::from_id_salt("update-menu").width(90.0).selected_text(label).show_ui(ui, |ui| {
        ui.set_max_width(280.0);
        if let Some(n) = &notice {
            ui.label(format!("{} is out.", n.tag));
            if ui.button("Open release page").clicked() {
                update_check::open_release_page(&n.url);
            }
            if ui.button("Skip this version").clicked() {
                updates.skip(&n.tag);
            }
            if ui.button("Dismiss").clicked() {
                updates.dismiss();
            }
            ui.separator();
        }
        let mut on = updates.state.enabled;
        if ui.checkbox(&mut on, "Check for updates").changed() {
            updates.set_enabled(on);
        }
        let note = "Off by default. When on, at most once a day, it asks GitHub for the latest release. Sent: your IP address and this plugin's version. Nothing is downloaded or installed.";
        ui.add(egui::Label::new(RichText::new(note).small()).wrap());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_colours_pass_contrast_on_every_panel() {
        use crate::accessibility::contrast;
        let rgb = |c: Color32| [c.r(), c.g(), c.b()];
        for background in [BACKGROUND, PANEL, GRAPH] {
            for text in [LABEL, TEXT, DIM, WARM, ACCENT] {
                let ratio = contrast(rgb(text), rgb(background));
                assert!(ratio >= 4.5, "{text:?} on {background:?}: {ratio:.2}");
            }
        }
    }

    #[test]
    fn describes_the_file() {
        let status = Status {
            name: "cab.wav".into(),
            file_channels: 2,
            file_sample_rate: 44_100.0,
            file_seconds: 0.5,
            used_seconds: 0.2,
            ..Status::default()
        };
        assert_eq!(details(&status), "Stereo · 44.1 kHz · 500 ms, using 200 ms");
        assert_eq!(duration(1.5), "1.50 s");
    }
}
