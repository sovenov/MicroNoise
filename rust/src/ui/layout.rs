use super::draw::*;
use crate::audio::{Device, Mode, VoiceEffect};
use crate::system::{Language, Settings, VolumeOptions};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DevicePicker {
    Input,
    Output,
    Monitor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PanelKind {
    Volume,
    Voice,
    Settings,
    Tools,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum VolumeRow {
    Input,
    Output,
    Extra(usize),
    Interval,
}
impl VolumeRow {
    pub fn value(self, options: &VolumeOptions) -> Option<u16> {
        match self {
            Self::Input => Some(options.input_level.into()),
            Self::Output => Some(options.output_level.into()),
            Self::Interval => Some(options.interval_seconds),
            Self::Extra(index) => options.extra_inputs.get(index).map(|row| row.level.into()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Drag,
    Center,
    Minimize,
    Hide,
    Power,
    Mode(Mode),
    SelectDevice(DevicePicker),
    Gain,
    Reset,
    Open(PanelKind),
    Link,
    ModalClose,
    ModalTitleClose,
    ModalApply,
    Voice(VoiceEffect),
    Language(Language),
    ToggleStartup,
    ToggleVolume,
    ToggleVolumeRow(VolumeRow),
    EditRow(VolumeRow),
    Step(VolumeRow, i8),
    Scroll(i8),
    Monitor,
    Record,
    Replay,
    Save,
    Quit,
    Restore,
}

pub(super) struct Hit {
    pub bounds: Rect,
    pub action: Action,
}
pub(super) struct NumericEdit {
    pub row: VolumeRow,
    pub value: String,
    pub select_all: bool,
}
impl NumericEdit {
    fn differs_from(&self, options: &VolumeOptions) -> bool {
        self.value.parse::<u16>().ok() != self.row.value(options)
    }
}
pub(super) enum Dialog {
    None,
    Volume {
        draft: VolumeOptions,
        applied: VolumeOptions,
        scroll: usize,
        found: Vec<String>,
    },
    Voice(VoiceEffect),
    Settings {
        language: Language,
        startup: bool,
        original: bool,
        readable: bool,
    },
    Tools,
}
impl Dialog {
    pub fn bounds(&self) -> Option<Rect> {
        match self {
            Dialog::None => None,
            Dialog::Volume { .. } => Some(Rect::new(175, 80, 590, 563)),
            Dialog::Voice(_) => Some(Rect::new(188, 97, 560, 498)),
            Dialog::Settings { .. } => Some(Rect::new(188, 163, 560, 366)),
            Dialog::Tools => Some(Rect::new(223, 237, 490, 218)),
        }
    }
}

pub(super) struct Model {
    pub settings: Settings,
    pub preview_names: Option<[&'static str; 3]>,
    pub devices: Vec<Device>,
    pub input: i32,
    pub output: i32,
    pub monitor: i32,
    pub running: bool,
    pub recording: bool,
    pub recorded: bool,
    pub playing: bool,
    pub recording_progress: f64,
    pub levels: (f64, f64),
    pub status: Option<String>,
    pub route: Option<String>,
    pub volume_status: Option<String>,
    pub modal_status: Option<String>,
    pub dialog: Dialog,
    pub focus: Option<Action>,
    pub focus_visible: bool,
    pub hovered: Option<Action>,
    pub pressed: Option<Action>,
    pub number_edit: Option<NumericEdit>,
    pub hits: Vec<Hit>,
}
impl Model {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            preview_names: None,
            devices: Vec::new(),
            input: -1,
            output: -1,
            monitor: -1,
            running: false,
            recording: false,
            recorded: false,
            playing: false,
            recording_progress: 0.0,
            levels: (0.0, 0.0),
            status: None,
            route: None,
            volume_status: None,
            modal_status: None,
            dialog: Dialog::None,
            focus: None,
            focus_visible: false,
            hovered: None,
            pressed: None,
            number_edit: None,
            hits: Vec::new(),
        }
    }
    pub fn tr<'a>(&self, ru: &'a str, en: &'a str) -> &'a str {
        tr(self.settings.language, ru, en)
    }
    pub fn device(&self, picker: DevicePicker) -> Option<&Device> {
        let i = match picker {
            DevicePicker::Input => self.input,
            DevicePicker::Output => self.output,
            DevicePicker::Monitor => self.monitor,
        };
        self.devices.iter().find(|d| d.index == i)
    }
    pub fn device_name(&self, picker: DevicePicker) -> &str {
        if let Some(names) = self.preview_names {
            return names[picker as usize];
        }
        self.device(picker).map_or("—", |d| d.name.as_str())
    }
    fn device_caption(&self, picker: DevicePicker) -> String {
        self.device(picker)
            .map_or_else(|| self.device_name(picker).into(), device_caption)
    }
    pub fn hit_at(&self, x: i32, y: i32) -> Option<Action> {
        self.hits
            .iter()
            .rev()
            .find(|hit| hit.bounds.contains(x, y))
            .map(|hit| hit.action)
    }
    pub fn displays(&self) -> Vec<Action> {
        self.hits
            .iter()
            .map(|h| h.action)
            .filter(|a| !matches!(a, Action::Drag | Action::ModalTitleClose))
            .collect()
    }
}

pub(super) fn device_caption(device: &Device) -> String {
    if device.host_api.eq_ignore_ascii_case("Windows WASAPI") {
        device.name.clone()
    } else {
        format!("{}  ·  {}", device.name, device.host_api)
    }
}
fn tr<'a>(language: Language, ru: &'a str, en: &'a str) -> &'a str {
    if language == Language::English {
        en
    } else {
        ru
    }
}

pub(super) const METER_AREA: Rect = Rect::new(498, 301, 400, 101);
pub(super) const GAIN_AREA: Rect = Rect::new(538, 548, 306, 33);
pub(super) const INPUT_PICKER: Rect = Rect::new(72, 535, 368, 32);
pub(super) const OUTPUT_PICKER: Rect = Rect::new(72, 609, 368, 32);
const THEME_BORDER: u32 = rgb(43, 49, 59);
const PRIMARY: u32 = rgb(26, 184, 93);
const CLOSE_HOVER: u32 = rgb(58, 31, 36);

struct Layout<'a> {
    draw: &'a mut Painter,
    hits: Vec<Hit>,
    focus: Option<Action>,
    hovered: Option<Action>,
    pressed: Option<Action>,
    edit: Option<&'a NumericEdit>,
}
impl Layout<'_> {
    fn bind(&mut self, r: Rect, a: Action) {
        self.hits.push(Hit {
            bounds: r,
            action: a,
        });
        if self.focus == Some(a) {
            self.draw.focus(r.inset(2));
        }
    }
    fn shades(&self, action: Action, normal: u32, hover: u32, pressed: u32) -> u32 {
        if self.hovered != Some(action) {
            normal
        } else if self.pressed == Some(action) {
            pressed
        } else {
            hover
        }
    }
    fn text(&mut self, r: Rect, t: &str, size: i32, bold: bool, color: u32) {
        self.draw.text(r, t, size, bold, color, Align::Left);
    }
    fn center(&mut self, r: Rect, t: &str, size: i32, bold: bool, color: u32) {
        self.draw.text(r, t, size, bold, color, Align::Center);
    }
    fn card(&mut self, r: Rect) {
        self.draw.box_frame(r, PANEL, BORDER);
    }
    fn button(&mut self, r: Rect, t: &str, a: Action, color: u32, enabled: bool, primary: bool) {
        if enabled {
            let fill = if primary {
                self.shades(a, PRIMARY, GREEN, rgb(19, 153, 76))
            } else if matches!(
                a,
                Action::ModalClose | Action::Record | Action::Replay | Action::Save
            ) {
                self.shades(a, TILE, THEME_BORDER, TRACK)
            } else {
                self.shades(a, BUTTON, TILE, THEME_BORDER)
            };
            self.draw.fill(r, fill);
        } else {
            self.draw.box_frame(r, TILE, THEME_BORDER);
        }
        self.center(r, t, 13, primary, if enabled { color } else { MUTED });
        if enabled {
            self.bind(r, a);
        }
    }
    fn dropdown(&mut self, r: Rect, t: &str, a: Action) {
        self.draw.box_frame(r, FIELD, BORDER);
        self.draw.fill(
            r.at(r.w - 13, 1, 12, r.h - 2),
            self.shades(a, FIELD, TILE, THEME_BORDER),
        );
        self.text(r.at(6, 0, r.w - 23, r.h), t, 13, false, TEXT);
        self.draw.line(
            r.x + r.w - 14,
            r.y + 2,
            r.x + r.w - 14,
            r.y + r.h - 2,
            BORDER,
        );
        let (x, y) = (r.x + r.w - 8, r.y + r.h / 2);
        for (offset, width) in [(-1, 7), (0, 5), (1, 3), (2, 1)] {
            self.draw
                .fill(Rect::new(x - width / 2, y + offset, width, 1), BLUE);
        }
        self.bind(r, a);
    }
    fn check(&mut self, r: Rect, t: &str, v: bool, a: Action, bold: bool, enabled: bool) {
        let bx = r.at(0, (r.h - 13) / 2, 13, 13);
        let fill = if enabled {
            self.shades(a, FIELD, TILE, THEME_BORDER)
        } else {
            FIELD
        };
        self.draw.box_frame(bx, fill, MUTED);
        if v {
            self.draw.line(bx.x + 2, bx.y + 6, bx.x + 5, bx.y + 9, TEXT);
            self.draw
                .line(bx.x + 5, bx.y + 9, bx.x + 10, bx.y + 3, TEXT);
        }
        self.text(
            r.at(19, 0, r.w - 19, r.h),
            t,
            13,
            bold,
            if enabled { TEXT } else { MUTED },
        );
        if enabled {
            self.bind(r, a);
        }
    }
    fn number(&mut self, r: Rect, value: u16, row: VolumeRow) {
        self.draw.box_frame(r, FIELD, BORDER);
        let edit = self.edit.filter(|field| field.row == row);
        let value = edit.map_or_else(|| value.to_string(), |field| field.value.clone());
        let text = r.at(3, 1, r.w - 19, r.h - 2);
        if edit.is_some_and(|field| field.select_all) {
            self.draw.fill(text, SELECTED);
        }
        self.center(
            text,
            &value,
            12,
            false,
            if edit.is_some() { GREEN } else { TEXT },
        );
        self.bind(r.at(1, 1, r.w - 16, r.h - 2), Action::EditRow(row));
        let x = r.x + r.w - 15;
        for (dy, increase) in [(0, true), (r.h / 2, false)] {
            let half = r.h / 2;
            let arrow = Rect::new(x, r.y + dy, 12, half);
            let action = Action::Step(row, if increase { 1 } else { -1 });
            let fill = self.shades(action, TILE, THEME_BORDER, TRACK);
            self.draw.box_frame(arrow, fill, BORDER);
            self.center(arrow, if increase { "▴" } else { "▾" }, 10, false, TEXT);
            self.bind(arrow, action);
        }
    }
    fn mode(&mut self, r: Rect, title: &str, desc: &str, image: &str, selected: bool, a: Action) {
        self.draw.box_frame(
            r,
            if selected {
                SELECTED
            } else {
                self.shades(a, PANEL, TILE, TILE)
            },
            if selected { GREEN } else { BORDER },
        );
        let tile = r.at(15, (r.h - 44) / 2, 44, 44);
        self.draw
            .round(tile, if selected { rgb(16, 39, 27) } else { TILE }, 5);
        if !self.draw.icon(tile.at(8, 8, 28, 28), image) {
            self.center(tile, "•", 21, true, GREEN);
        }
        self.text(r.at(74, r.h / 2 - 33, r.w - 113, 30), title, 15, true, TEXT);
        self.draw.text(
            r.at(74, r.h / 2 - 1, r.w - 118, 40),
            desc,
            12,
            false,
            MUTED,
            Align::Wrap,
        );
        let radio = r.at(r.w - 36, (r.h - 20) / 2, 20, 20);
        if !self
            .draw
            .icon(radio, if selected { "radio_on" } else { "radio_off" })
        {
            self.draw
                .circle(radio.inset(3), if selected { GREEN } else { BORDER });
            self.draw.circle(radio.inset(6), PANEL);
            if selected {
                self.draw.circle(radio.inset(8), GREEN);
            }
        }
        self.bind(r, a);
    }
}

pub(super) fn paint(p: &mut Painter, m: &mut Model) {
    let mut l = Layout {
        draw: p,
        hits: Vec::with_capacity(42),
        focus: m.focus.filter(|_| m.focus_visible),
        hovered: m.hovered,
        pressed: m.pressed,
        edit: m.number_edit.as_ref(),
    };
    main(&mut l, m);
    if !matches!(m.dialog, Dialog::None) {
        l.hits.clear();
        dialog(&mut l, m);
    }
    m.hits = l.hits;
}

fn main(l: &mut Layout<'_>, m: &Model) {
    let t = |ru, en| m.tr(ru, en);
    l.draw.fill(Rect::new(0, 0, WIDTH, HEIGHT), BG);
    l.draw.fill(Rect::new(0, 0, WIDTH, 61), PANEL);
    l.draw
        .box_frame(Rect::new(15, 9, 50, 44), rgb(16, 39, 27), rgb(23, 58, 40));
    l.draw.icon(Rect::new(21, 13, 38, 36), "brand");
    l.text(Rect::new(80, 8, 500, 26), "MicroNoise", 19, true, TEXT);
    l.text(
        Rect::new(80, 37, 500, 20),
        t("Шумоподавление микрофона", "Microphone noise suppression"),
        12,
        false,
        MUTED,
    );
    let center = Rect::new(789, 11, 45, 39);
    l.bind(Rect::new(0, 0, center.x - 2, 61), Action::Drag);
    l.draw
        .fill(center, l.shades(Action::Center, PANEL, TILE, THEME_BORDER));
    let (cx, cy) = (center.x + center.w / 2, center.y + center.h / 2);
    for dx in [-1, 1] {
        for dy in [-1, 1] {
            let (x, y) = (cx + 8 * dx, cy + 8 * dy);
            l.draw.line(x, y, x - 5 * dx, y, MUTED);
            l.draw.line(x, y, x, y - 5 * dy, MUTED);
        }
    }
    l.draw.frame(Rect::new(cx - 4, cy - 4, 9, 9), MUTED);
    l.bind(center, Action::Center);
    let minimize = Rect::new(834, 11, 46, 39);
    l.draw.fill(
        minimize,
        l.shades(Action::Minimize, PANEL, TILE, THEME_BORDER),
    );
    l.center(minimize, "—", 19, false, MUTED);
    l.bind(minimize, Action::Minimize);
    let close = Rect::new(881, 11, 45, 39);
    l.draw.fill(
        close,
        l.shades(Action::Hide, PANEL, CLOSE_HOVER, rgb(79, 38, 45)),
    );
    l.center(close, "×", 23, false, MUTED);
    l.bind(close, Action::Hide);

    l.card(Rect::new(19, 69, 900, 133));
    l.text(
        Rect::new(47, 98, 735, 44),
        t("Шумоподавление микрофона", "Microphone noise suppression"),
        27,
        true,
        TEXT,
    );
    let hero = if m.settings.power_on {
        t(
            "Обработанный голос направляется в выбранный виртуальный микрофон.",
            "The processed voice is routed to the selected virtual microphone.",
        )
    } else {
        t(
            "Обработка и передача звука временно остановлены.",
            "Audio processing and routing are temporarily stopped.",
        )
    };
    l.text(Rect::new(47, 146, 735, 31), hero, 13, false, MUTED);
    let power = Rect::new(816, 80, 78, 78);
    if !l.draw.icon(
        power,
        if m.settings.power_on {
            "power_face_on"
        } else {
            "power_face_off"
        },
    ) {
        l.center(
            power,
            "⏻",
            45,
            true,
            if m.settings.power_on { GREEN } else { MUTED },
        );
    }
    l.bind(power, Action::Power);
    l.center(
        Rect::new(796, 163, 118, 27),
        if m.settings.power_on {
            t("Включено", "On")
        } else {
            t("Выключено", "Off")
        },
        13,
        true,
        if m.settings.power_on { GREEN } else { MUTED },
    );

    l.card(Rect::new(19, 218, 442, 261));
    l.text(
        Rect::new(43, 234, 396, 24),
        t("РЕЖИМ ШУМОПОДАВЛЕНИЯ", "NOISE SUPPRESSION MODE"),
        11,
        true,
        GREEN,
    );
    l.mode(
        Rect::new(36, 270, 408, 90),
        t("Лёгкий", "Light"),
        t(
            "Подавляет фоновый шум и гул вентиляторов",
            "Suppresses background noise and fan hum",
        ),
        "leaf",
        m.settings.mode == Mode::Light,
        Action::Mode(Mode::Light),
    );
    l.mode(Rect::new(36,372,408,90),t("Интенсивный","Intense"),
        t("Дополнительно подавляет звуки клавиатуры,\nщелчки мыши и ваши вздохи в микрофон",
          "Additionally suppresses keyboard sounds,\nmouse clicks and your breathing into the mic"),
        "equalizer",m.settings.mode==Mode::Strong,Action::Mode(Mode::Strong));

    l.card(Rect::new(19, 491, 442, 157));
    for (rect, caption, glyph, picker) in [
        (
            INPUT_PICKER,
            t("Исходный микрофон", "Source microphone"),
            "mic",
            DevicePicker::Input,
        ),
        (
            OUTPUT_PICKER,
            t("Виртуальный микрофон", "Virtual microphone"),
            "monitor",
            DevicePicker::Output,
        ),
    ] {
        l.text(Rect::new(43, rect.y - 29, 390, 25), caption, 13, true, TEXT);
        l.draw.icon(Rect::new(42, rect.y + 5, 22, 22), glyph);
        l.dropdown(
            rect,
            &m.device_caption(picker),
            Action::SelectDevice(picker),
        );
    }

    l.card(Rect::new(477, 218, 442, 379));
    l.text(
        Rect::new(501, 234, 396, 24),
        t("СИГНАЛ МИКРОФОНА", "MICROPHONE SIGNAL"),
        11,
        true,
        GREEN,
    );
    l.text(
        Rect::new(501, 256, 396, 32),
        t("Входной и выходной уровень", "Input and output levels"),
        17,
        true,
        TEXT,
    );
    meters(l.draw, m);
    l.text(
        Rect::new(501, 410, 396, 27),
        t(
            "Говорите в микрофон, чтобы увидеть входной и выходной уровни.",
            "Speak into the microphone to see the input and output levels.",
        ),
        11,
        false,
        MUTED,
    );
    l.draw.fill(Rect::new(498, 448, 400, 1), BORDER);
    l.text(
        Rect::new(501, 464, 396, 26),
        t("Усиление голоса (gain)", "Voice gain"),
        13,
        true,
        TEXT,
    );
    l.text(
        Rect::new(501, 489, 396, 24),
        t(
            "Применяется после шумоподавления",
            "Applied after noise suppression",
        ),
        12,
        false,
        MUTED,
    );
    let gain = format!("+{} {}", m.settings.gain_db, t("дБ", "dB"));
    l.text(Rect::new(501, 523, 150, 27), &gain, 13, true, GREEN);
    l.button(
        Rect::new(821, 523, 77, 27),
        t("Сбросить", "Reset"),
        Action::Reset,
        MUTED,
        true,
        false,
    );
    l.text(
        Rect::new(501, 555, 36, 20),
        t("0 дБ", "0 dB"),
        11,
        false,
        MUTED,
    );
    l.draw.text(
        Rect::new(844, 555, 54, 20),
        t("+30 дБ", "+30 dB"),
        11,
        false,
        MUTED,
        Align::Right,
    );
    l.draw.fill(Rect::new(546, 562, 290, 6), TRACK);
    let length = (m.settings.gain_db.clamp(0.0, 30.0) * 290.0 / 30.0).round() as i32;
    l.draw.fill(Rect::new(546, 562, length, 6), GREEN);
    if !l
        .draw
        .icon(Rect::new(535 + length, 554, 22, 22), "gain_thumb")
    {
        l.draw.circle(Rect::new(538 + length, 557, 16, 16), GREEN);
        l.draw.circle(Rect::new(540 + length, 559, 12, 12), TEXT);
    }
    l.bind(GAIN_AREA, Action::Gain);

    l.button(
        Rect::new(19, 654, 149, 25),
        t("Фиксация громкости…", "Volume lock…"),
        Action::Open(PanelKind::Volume),
        GREEN,
        true,
        false,
    );
    l.button(
        Rect::new(177, 654, 145, 25),
        t("Обработка голоса…", "Voice effects…"),
        Action::Open(PanelKind::Voice),
        GREEN,
        true,
        false,
    );
    let tools = Rect::new(331, 654, 179, 25);
    l.button(
        tools,
        t("Мониторинг и запись…", "Monitoring and recording…"),
        Action::Open(PanelKind::Tools),
        GREEN,
        true,
        false,
    );
    match m.dialog {
        Dialog::Volume { .. } => l.draw.frame(Rect::new(19, 654, 149, 25), GREEN),
        Dialog::Voice(_) => l.draw.frame(Rect::new(177, 654, 145, 25), GREEN),
        Dialog::Tools => l.draw.frame(tools, GREEN),
        _ => {}
    }
    let status_bounds = Rect::new(501, 621, 397, 25);
    if let Some(status) = &m.status {
        l.text(status_bounds, status, 11, false, ERROR);
    } else if m.settings.power_on && !m.running {
        let status = if m.input < 0 {
            t("Выберите исходный микрофон", "Select a source microphone")
        } else if m.output < 0 {
            t(
                "Установите или выберите виртуальный кабель",
                "Install or select a virtual cable",
            )
        } else {
            t("Открытие устройств…", "Opening audio devices…")
        };
        l.text(status_bounds, status, 11, false, MUTED);
    }
    l.draw.text(
        Rect::new(689, 654, 179, 25),
        "open source · github.com/sovenov",
        11,
        false,
        rgb(51, 53, 55),
        Align::Right,
    );
    l.bind(Rect::new(689, 654, 179, 25), Action::Link);
    let gear = Rect::new(879, 654, 38, 25);
    let settings = Action::Open(PanelKind::Settings);
    l.draw
        .fill(gear, l.shades(settings, BUTTON, TILE, THEME_BORDER));
    l.draw.gear(gear, MUTED);
    l.bind(gear, settings);
    if matches!(m.dialog, Dialog::Settings { .. }) {
        l.draw.frame(gear, GREEN);
    }
}
pub(super) fn meters(p: &mut Painter, m: &Model) {
    let t = |ru, en| m.tr(ru, en);
    let v = if m.running { m.levels } else { (0., 0.) };
    for (y, label, n, c) in [
        (301, t("Входной сигнал", "Input signal"), v.0, GREEN),
        (358, t("Выходной сигнал", "Output signal"), v.1, BLUE),
    ] {
        let n = n.clamp(0.0, 100.0);
        p.fill(Rect::new(498, y, 400, 43), PANEL);
        p.text(
            Rect::new(501, y, 316, 25),
            label,
            13,
            true,
            TEXT,
            Align::Left,
        );
        p.text(
            Rect::new(836, y, 59, 25),
            &format!("{}%", n.round() as i32),
            13,
            true,
            c,
            Align::Right,
        );
        p.round(Rect::new(498, y + 31, 400, 12), TRACK, 2);
        p.round(Rect::new(498, y + 31, (n * 4.0).round() as i32, 12), c, 2);
    }
}

fn dialog(l: &mut Layout<'_>, m: &Model) {
    let t = |ru, en| m.tr(ru, en);
    let Some(r) = m.dialog.bounds() else {
        return;
    };
    let title = match m.dialog {
        Dialog::None => return,
        Dialog::Volume { .. } => t("Фиксация громкости устройств", "Device volume lock"),
        Dialog::Voice(_) => t("Обработка голоса", "Voice effects"),
        Dialog::Settings { .. } => t("Настройки", "Settings"),
        Dialog::Tools => t("Мониторинг и запись", "Monitoring and recording"),
    };
    l.draw
        .fill(Rect::new(r.x - 3, r.y - 2, r.w + 8, r.h + 9), BLACK);
    l.card(r);
    l.draw.fill(r.at(1, 1, r.w - 2, 24), WHITE);
    l.text(r.at(9, 1, r.w - 60, 24), title, 12, false, BLACK);
    let x = r.at(r.w - 33, 1, 32, 24);
    let close_title = Action::ModalTitleClose;
    let hovered = l.hovered == Some(close_title);
    l.draw.fill(
        x,
        l.shades(close_title, WHITE, rgb(232, 17, 35), rgb(195, 20, 36)),
    );
    l.center(x, "×", 19, false, if hovered { TEXT } else { BLACK });
    l.bind(x, close_title);
    let apply = r.at(22, r.h - 58, 106, 40);
    let close = r.at(r.w - 103, r.h - 58, 81, 40);
    match &m.dialog {
        Dialog::Volume {
            draft,
            applied,
            scroll,
            found,
        } => {
            l.check(
                r.at(25, 39, 535, 30),
                t(
                    "Автоматически поддерживать заданную громкость",
                    "Keep the specified volume automatically",
                ),
                draft.enabled,
                Action::ToggleVolume,
                true,
                true,
            );
            l.draw.text(r.at(27,76,539,51),t(
                "Системные уровни Windows для выбранных устройств и дополнительных виртуальных микрофонов. Если уровень изменится, MicroNoise восстановит его. Работает и в трее. Усиление gain настраивается отдельно.",
                "Windows volumes for selected devices and additional virtual microphones. MicroNoise restores changed volumes, including while in the tray. Voice gain is set separately."
            ),12,false,MUTED,Align::Wrap);
            for (y, label, picker, row, checked, val) in [
                (
                    140,
                    t("Исходный микрофон", "Source microphone"),
                    DevicePicker::Input,
                    VolumeRow::Input,
                    draft.input_enabled,
                    draft.input_level,
                ),
                (
                    203,
                    t("Виртуальный микрофон", "Virtual microphone"),
                    DevicePicker::Output,
                    VolumeRow::Output,
                    draft.output_enabled,
                    draft.output_level,
                ),
            ] {
                l.check(
                    r.at(25, y, 462, 28),
                    label,
                    checked,
                    Action::ToggleVolumeRow(row),
                    true,
                    true,
                );
                l.text(
                    r.at(44, y + 27, 462, 25),
                    m.device_name(picker),
                    12,
                    false,
                    MUTED,
                );
                l.number(r.at(493, y + 3, 52, 23), val.into(), row);
                l.text(r.at(555, y + 3, 26, 23), "%", 12, false, MUTED);
            }
            l.text(
                r.at(25, 268, 541, 27),
                t(
                    "Виртуальные микрофоны Windows (запись)",
                    "Windows virtual microphones (recording)",
                ),
                13,
                true,
                TEXT,
            );
            l.text(
                r.at(25, 297, 541, 24),
                t(
                    "CABLE Output, Line 1, Line 2 — для браузера и других программ.",
                    "CABLE Output, Line 1, Line 2 — for browsers and other applications.",
                ),
                12,
                false,
                MUTED,
            );
            if draft.extra_inputs.is_empty() {
                l.text(
                    r.at(25, 324, 540, 24),
                    t(
                        "Виртуальные устройства записи не обнаружены.",
                        "No virtual recording devices found.",
                    ),
                    12,
                    false,
                    MUTED,
                );
            }
            for (position, extra) in draft.extra_inputs.iter().enumerate().skip(*scroll).take(3) {
                let y = 325 + ((position - *scroll) as i32) * 26;
                let available = found
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(&extra.endpoint_id));
                let row = VolumeRow::Extra(position);
                let caption = if available {
                    extra.name.clone()
                } else {
                    format!("{} ({})", extra.name, t("не подключено", "unavailable"))
                };
                l.check(
                    r.at(25, y, 444, 25),
                    &caption,
                    extra.enabled,
                    Action::ToggleVolumeRow(row),
                    false,
                    true,
                );
                l.number(r.at(480, y + 1, 52, 23), extra.level.into(), row);
                l.text(r.at(542, y + 1, 17, 23), "%", 12, false, MUTED);
            }
            if draft.extra_inputs.len() > 3 {
                for (y, label, change) in [(325, "▴", -1), (389, "▾", 1)] {
                    let a = r.at(554, y, 14, 15);
                    l.center(a, label, 10, false, MUTED);
                    l.bind(a, Action::Scroll(change));
                }
                l.draw.fill(r.at(560, 343, 2, 45), TRACK);
            }
            l.text(
                r.at(25, 409, 130, 25),
                t("Проверять каждые", "Check every"),
                13,
                false,
                TEXT,
            );
            l.number(
                r.at(151, 410, 54, 23),
                draft.interval_seconds,
                VolumeRow::Interval,
            );
            l.text(
                r.at(216, 408, 90, 26),
                t("с (1–300)", "s (1–300)"),
                12,
                false,
                MUTED,
            );
            let status = m.modal_status.as_ref().or(m.volume_status.as_ref());
            if let Some(s) = status {
                l.draw.text(
                    r.at(25, 445, 543, 40),
                    s,
                    12,
                    false,
                    if m.modal_status.is_some() {
                        ERROR
                    } else {
                        MUTED
                    },
                    Align::Wrap,
                );
            }
            l.button(
                apply,
                t("Применить", "Apply"),
                Action::ModalApply,
                TEXT,
                draft != applied
                    || m.number_edit
                        .as_ref()
                        .is_some_and(|edit| edit.differs_from(draft)),
                true,
            );
        }
        Dialog::Voice(selected) => {
            l.text(
                r.at(22, 37, 520, 27),
                t(
                    "Пресет применяется после шумоподавления и усиления голоса.",
                    "The preset is applied after noise suppression and voice gain.",
                ),
                12,
                false,
                MUTED,
            );
            for (n, preset, image, ru, en) in [
                (
                    0,
                    VoiceEffect::None,
                    "power_off",
                    "Голос без дополнительных эффектов.",
                    "Voice without additional effects.",
                ),
                (
                    1,
                    VoiceEffect::Announcer,
                    "equalizer",
                    "Плотный, ровный голос с мягкой компрессией в стиле радио.",
                    "A clear, even radio voice with gentle compression.",
                ),
                (
                    2,
                    VoiceEffect::Headset2005,
                    "mic",
                    "Плотная середина и лёгкая окраска старой гарнитуры.",
                    "The fuller midrange and mild coloration of an older headset.",
                ),
                (
                    3,
                    VoiceEffect::SmallHall,
                    "monitor",
                    "Короткая реверберация с разборчивым голосом на переднем плане.",
                    "A short reverb that keeps the voice clear and in front.",
                ),
            ] {
                l.mode(
                    r.at(22, 70 + n * 77, 516, 69),
                    preset_name(m.settings.language, preset),
                    t(ru, en),
                    image,
                    *selected == preset,
                    Action::Voice(preset),
                );
            }
            let current = format!(
                "{}{}",
                t("Текущий пресет: ", "Current preset: "),
                preset_name(m.settings.language, m.settings.voice_effect)
            );
            l.text(
                r.at(25, 386, 510, 34),
                &current,
                13,
                false,
                if m.settings.voice_effect == VoiceEffect::None {
                    MUTED
                } else {
                    GREEN
                },
            );
            l.button(
                apply,
                t("Применить", "Apply"),
                Action::ModalApply,
                TEXT,
                *selected != m.settings.voice_effect,
                true,
            );
        }
        Dialog::Settings {
            language,
            startup,
            original,
            readable,
        } => {
            l.draw.fill(r.at(22, 41, 516, 81), FIELD);
            l.text(
                r.at(35, 50, 480, 30),
                t("Язык интерфейса", "Interface language"),
                14,
                true,
                TEXT,
            );
            l.check(
                r.at(35, 85, 113, 26),
                "Русский",
                *language == Language::Russian,
                Action::Language(Language::Russian),
                false,
                true,
            );
            l.check(
                r.at(151, 85, 125, 26),
                "English",
                *language == Language::English,
                Action::Language(Language::English),
                false,
                true,
            );
            l.draw.fill(r.at(22, 134, 516, 81), FIELD);
            l.text(
                r.at(35, 143, 480, 30),
                t("Автозапуск", "Startup"),
                14,
                true,
                TEXT,
            );
            l.check(
                r.at(35, 174, 480, 27),
                t(
                    "Запускать MicroNoise при входе этого пользователя в Windows",
                    "Start MicroNoise when this user signs in to Windows",
                ),
                *startup,
                Action::ToggleStartup,
                false,
                *readable,
            );
            if let Some(s) = &m.modal_status {
                l.text(r.at(22, 219, 517, 25), s, 12, false, ERROR);
            }
            let about = format!(
                "MicroNoise {} · Rust · Win32 · Windows Core Audio",
                env!("CARGO_PKG_VERSION")
            );
            l.center(r.at(20, 249, r.w - 40, 23), &about, 12, false, MUTED);
            l.center(
                r.at(20, 270, r.w - 40, 22),
                "PortAudio · SpeexDSP · RNNoise 1.22",
                12,
                false,
                MUTED,
            );
            l.button(
                apply,
                t("Применить", "Apply"),
                Action::ModalApply,
                TEXT,
                *language != m.settings.language || *startup != *original,
                true,
            );
        }
        Dialog::Tools => {
            l.text(
                r.at(22, 35, 446, 23),
                t("Устройство прослушивания", "Monitoring device"),
                13,
                true,
                TEXT,
            );
            l.dropdown(
                r.at(22, 61, 446, 28),
                &m.device_caption(DevicePicker::Monitor),
                Action::SelectDevice(DevicePicker::Monitor),
            );
            l.check(
                r.at(22, 96, 445, 23),
                t("Прослушивать микрофон", "Monitor microphone"),
                m.settings.monitor_enabled,
                Action::Monitor,
                false,
                true,
            );
            l.button(
                r.at(22, 132, 141, 30),
                if m.recording {
                    t("Остановить запись", "Stop recording")
                } else {
                    t("Записать 10 с", "Record 10 s")
                },
                Action::Record,
                TEXT,
                m.running || m.recording,
                false,
            );
            l.button(
                r.at(170, 132, 131, 30),
                if m.playing {
                    t("Остановить", "Stop playback")
                } else {
                    t("Прослушать", "Play recording")
                },
                Action::Replay,
                TEXT,
                (m.recorded && !m.recording) || m.playing,
                false,
            );
            l.button(
                r.at(309, 132, 158, 30),
                t("Сохранить WAV…", "Save WAV…"),
                Action::Save,
                TEXT,
                m.recorded && !m.recording,
                false,
            );
            if m.recording || m.recorded {
                let status = if m.recording {
                    format!(
                        "{} {}%",
                        t("Запись…", "Recording…"),
                        (m.recording_progress * 100.0).round() as i32
                    )
                } else {
                    t("Запись готова", "Recording ready").to_string()
                };
                l.text(r.at(22, 170, 340, 38), &status, 12, false, MUTED);
            } else if let Some(route) = &m.route {
                l.text(r.at(22, 170, 340, 38), route, 11, false, MUTED);
            }
            l.button(
                r.at(r.w - 103, 174, 81, 31),
                t("Закрыть", "Close"),
                Action::ModalClose,
                TEXT,
                true,
                false,
            );
            return;
        }
        Dialog::None => return,
    }
    l.button(
        close,
        t("Закрыть", "Close"),
        Action::ModalClose,
        TEXT,
        true,
        false,
    );
}

pub(super) fn preset_name(lang: Language, effect: VoiceEffect) -> &'static str {
    let (ru, en) = match effect {
        VoiceEffect::None => ("Без эффектов", "No effects"),
        VoiceEffect::Announcer => ("Диктор", "Announcer"),
        VoiceEffect::Headset2005 => ("Гарнитура 2005", "Headset 2005"),
        VoiceEffect::SmallHall => ("Небольшой зал", "Small hall"),
    };
    tr(lang, ru, en)
}
