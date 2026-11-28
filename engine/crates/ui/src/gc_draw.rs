//! The Galactic Conquest galaxy screen as BF2 lays it out (`ifs_freeform_main`
//! and the `ifs_freeform_fleet` screen over it), painted by the HUD pass in
//! the shell's 512 × 448 space with the shell's own pieces and fonts.
//!
//! What the disc's scripts give [V] (`ifs_freeform_main.luac`, function
//! numbers are the chunk's prototypes):
//! - **Letterbox** (f42 pc 164-202): two black `blank_icon` bars across the
//!   whole screen, each 1/8 of its height (the PC's 0.09375 is not used:
//!   the port draws the PS2 screen).
//! - **Title** (f42 pc 16-77): the screen's name on the title bar
//!   (`bf2_buttons_topleft / title_center / topright`), centred, sitting on
//!   the top bar's lower edge (f42 pc 34-37: the bar's height less the
//!   font's and half `gButtonHeightPad`).
//! - **Tabs** (f43 pc 15-137, the console branch): "Bonus" top left beside
//!   the L1 icon and "Units" top right beside the R1 icon, on the item
//!   pieces, 0.3 of the safe width wide.
//! - **Player** (f42 pc 78-163, f31): the controlling player's faction seal
//!   (`seal_<side>`, 32 × 32, alpha 0.7, in the team colour) centred at 0.15
//!   of the height, the profile name right-aligned 18 left of it (alpha 0.7)
//!   and the credits ("%s0 Credits") left-aligned 20 right of it in the
//!   credits colour (yellow, red when short).
//! - **Info** (f42 pc 203-319, `ifs_freeform_fleet` f9, main f10): a button
//!   window with the planet's name (caption, small, team colour), an action
//!   line right-aligned (subcaption) and the tiny lines under them
//!   (victory resources, planetary bonus, the base's name).
//! - **Help** (f42 pc 385-432): End Turn (Square) above Accept (Cross) on
//!   the right, Help (Select) above Back (Triangle) on the left, the upper
//!   lines 34 and the lower 15 above the bottom.
//! - **Map** (f24-f30): the hyperspace lanes as `lane_selected` beams, the
//!   planets' halo / star flare / seal particles and the fleet icons; the
//!   game projects them ([`Sprite`], [`Beam`]) and they are drawn first.
//!
//! `[ours]` PROVISIONAL placements where the scripts leave the engine to
//! decide (measure: a PS2 frame of `ifs_freeform_fleet`): the title and the
//! tabs sit on the top bar's lower edge (the PC's rule: the console hangs
//! them from `yTop`, which no script sets), the title bar is the small
//! font's height plus the pad, and the popups (save menu, battle,
//! purchases) are the shell's vertical stack over a veil.

use crate::hud_draw::{color, Ctx, HudArt, HudFrame, Quad, Screen};
use crate::hud_tree::{HAlign, Hud};
use crate::input_icons::{pad_sheet, IconSet, PadButton, Prompt};
use crate::spawn_draw::{item_pieces, screen_at, Anchor, PIECE_ALPHA, TITLE_PIECES};
use crate::typography::{tint, Tint, BODY, ITEM, LIST, ROW_H, ROW_PITCH, TITLE};
use glam::{Mat4, Vec3};

/// The height share of each letterbox bar (f42 pc 7-11, console).
pub const LETTERBOX: f32 = 0.125;
/// The title bar's height: the small set's line plus `gButtonHeightPad`.
pub const BAR_H: f32 = 24.0;
/// `gButtonHeightPad` (`re-bf2-shell.md` §3.2).
pub const BUTTON_PAD: f32 = 6.0;
/// The safe area across (`re-bf2-shell.md` §3.5).
pub const SAFE_X: [f32; 2] = [25.6, 486.4];
/// The player strip's top: 0.15 of the height (f42 pc 92, console).
pub const PLAYER_Y: f32 = 0.15 * 448.0;
/// The seal's box about the strip's centre and the texts' gaps (f42 pc
/// 114-160).
pub const SEAL: [f32; 4] = [-16.0, 0.0, 16.0, 32.0];
pub const NAME_GAP: f32 = 18.0;
pub const CREDITS_GAP: f32 = 20.0;
/// The safe area's size (`ScriptCB_GetSafeScreenInfo`, `re-bf2-shell.md` §3.5).
pub const SAFE_W: f32 = 460.8;
pub const SAFE_H: f32 = 403.2;
/// The info window (f42 pc 203-319 [V], `ifelem_buttonwindow` [V]): a
/// `border_3_pieces` frame 32 wider and taller than its text area, centred
/// on a container at 0.9 of the height lifted by half its height (so its
/// bottom edge is at 0.9). The text area is 0.95 of the safe width across
/// and, on the console, 0.2 of the safe height plus a small line and 5
/// down: the caption and subcaption on its top line, the tiny text 5 under
/// them.
pub const INFO_TEXT_W: f32 = 0.95 * SAFE_W;
pub const INFO_TEXT_H: f32 = 0.2 * SAFE_H + BODY.size + 5.0;
pub const INFO_BOTTOM: f32 = 0.9 * 448.0;
pub const INFO: [f32; 4] = [
    256.0 - (INFO_TEXT_W + 32.0) * 0.5,
    INFO_BOTTOM - INFO_TEXT_H - 32.0,
    256.0 + (INFO_TEXT_W + 32.0) * 0.5,
    INFO_BOTTOM,
];
pub const INFO_INSET: f32 = 16.0;
/// The help lines' centre lines: 15 and 34 above the safe bottom (f42 pc
/// 385-432 [V]); `NewHelptext` (`ifelem_helptext` [V]) puts the pad icon
/// (`gHelptextIconWidth` × `gHelptextIconHeight`, 11 × 12 on the console,
/// `interface_util` [V]) on the line beside the anchor and the label 20
/// from the anchor, its top 8 above the line.
pub const HELP_LOW: f32 = 425.6 - 15.0;
pub const HELP_HIGH: f32 = 425.6 - 34.0;
const ICON: [f32; 2] = [11.0, 12.0];
const LABEL_X: f32 = 20.0;
const LABEL_RISE: f32 = 8.0;
/// The tabs (f43 pc 15-137 [V]): the label's box 0.3 of the safe width
/// across, 0.05 of it in from the safe edge, and the L1 / R1 icon 32 square
/// at the edge.
pub const TAB_W: f32 = 0.3 * SAFE_W;
pub const TAB_X: f32 = 0.05 * SAFE_W;
pub const TAB_ICON: f32 = 32.0;

/// `[ours]` The popups: the band they are centred in (between the bars),
/// how many rows still take the stack's large bars, the compact bars, the
/// body box's least width, inset, gap and line cap. replace: the disc's own
/// `ifs_freeform_menu` / `ifs_freeform_battle` / purchase screen layouts once
/// they are built.
pub const POPUP_AREA: [f32; 2] = [60.0, 388.0];
pub const POPUP_FULL_ROWS: usize = 6;
pub const COMPACT_ROW_H: f32 = 19.0;
pub const COMPACT_PITCH: f32 = 21.0;
pub const POPUP_BODY_W: f32 = 340.0;
const BODY_INSET: f32 = 10.0;
const BODY_GAP: f32 = 8.0;
const POPUP_BODY_LINES: usize = 9;

/// `ifs_freeform_menu`'s vertical buttons (`ifsfreeformmenu_vbutton_layout`
/// [V]): at least 260 wide, 5 between rows.
pub const PAUSE_WIDTH: f32 = 260.0;
pub const PAUSE_SPACING: f32 = 5.0;

/// Box ids in [`HudFrame::boxes`] for the pointer: a help line, a popup row,
/// a tab.
pub const BOX_HELP: usize = 0x6C_0000;
pub const BOX_ROW: usize = 0x6C_1000;
pub const BOX_TAB: usize = 0x6C_2000;

/// One camera-facing particle the map draws (`DrawParticleAt`), already in
/// window pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Sprite {
    pub sheet: String,
    pub at: [f32; 2],
    /// Half the square's side, window pixels.
    pub half: f32,
    pub rgb: [f32; 3],
    pub alpha: f32,
    pub additive: bool,
}

/// One `DrawBeamBetween` strip in window pixels: its ends, its half width
/// at each end, the texture's U at each end and its alpha.
#[derive(Debug, Clone, PartialEq)]
pub struct Beam {
    pub sheet: String,
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub half: [f32; 2],
    pub u: [f32; 2],
    pub rgb: [f32; 3],
    pub alpha: f32,
}

/// The player strip (f31).
#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    pub name: String,
    pub seal: String,
    pub seal_rgb: [f32; 3],
    pub credits: String,
    pub credits_rgb: [f32; 3],
}

/// The info window's texts (empty strings hide a part).
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    pub caption: String,
    pub caption_tint: Tint,
    pub subcaption: String,
    pub subcaption_tint: Tint,
    pub text: String,
}

/// The four help lines (f42 pc 385-432).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpKey {
    /// Square, right, upper: End Turn.
    Misc,
    /// Cross, right, lower.
    Accept,
    /// Select, left, upper: Help.
    Misc2,
    /// Triangle, left, lower.
    Back,
}

impl HelpKey {
    pub const ALL: [HelpKey; 4] = [
        HelpKey::Misc,
        HelpKey::Accept,
        HelpKey::Misc2,
        HelpKey::Back,
    ];

    fn index(self) -> usize {
        self as usize
    }

    pub fn from_box(id: usize) -> Option<HelpKey> {
        id.checked_sub(BOX_HELP)
            .and_then(|k| Self::ALL.get(k).copied())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Help {
    pub key: HelpKey,
    pub text: String,
}

/// A popup's row.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub label: String,
    pub enabled: bool,
}

/// A vertical stack over a veil: an optional body in a bordered box, the
/// title bar and the rows.
#[derive(Debug, Clone, PartialEq)]
pub struct Popup {
    pub title: String,
    pub body: Vec<String>,
    pub rows: Vec<Row>,
    pub focus: usize,
    /// The focused row's alpha (`crate::shell_feel::Pulse`).
    pub pulse: f32,
    pub style: PopupStyle,
}

/// Where a popup's stack stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopupStyle {
    /// `[ours]` A box of text over its buttons, over a veil (the tutorial's
    /// pages; `Popup_Tutorial` is not traced).
    #[default]
    Dialog,
    /// `ifs_freeform_menu` [V]: the vertical buttons (`gMenuButtonFont`,
    /// 260 wide at least, 5 between rows) centred at
    /// `gDefaultButtonScreenRelativeY` 0.6 over the bare galaxy.
    Pause,
    /// `ifs_sp_campaign` [V]: the shell's left-justified stack centred at
    /// half the height, over the shell movie.
    Left,
}

/// `ifs_freeform_end` [V] (main pc 0-30, f0 pc 19-60): `ig_victory_defeat`
/// 256 × 64 just above the centre (its Victory half when the player's side
/// won, its Defeat half otherwise) in the winner's colour, the winner's line
/// in the large font under it, 300 wide.
#[derive(Debug, Clone, PartialEq)]
pub struct Banner {
    pub uv: [f32; 4],
    pub rgb: [f32; 3],
    pub text: String,
}

/// Everything the galaxy screen shows this frame.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Page {
    pub beams: Vec<Beam>,
    pub sprites: Vec<Sprite>,
    /// The bars, title, tabs, player and info (the campaign picker over the
    /// shell movie has only a popup).
    pub chrome: bool,
    pub title: String,
    /// "Bonus" and "Units", or none.
    pub tabs: Option<[String; 2]>,
    pub player: Option<Player>,
    pub info: Option<Info>,
    pub help: Vec<Help>,
    pub popup: Option<Popup>,
    /// A one-line notice over the info window (a refused move).
    pub notice: Option<String>,
    /// The shell movie behind everything (the campaign picker).
    pub movie: bool,
    pub banner: Option<Banner>,
}

/// Lay the galaxy screen out for a `size` window.
pub fn draw(hud: &Hud, art: &HudArt, page: &Page, size: [f32; 2]) -> HudFrame {
    let mut ctx = Ctx {
        hud,
        art,
        out: HudFrame::default(),
        clip: None,
    };
    ctx.gc_page(page, size);
    ctx.out
}

const NONE: usize = usize::MAX;
const WINDOW: Screen = Screen {
    origin: [0.0, 0.0],
    scale: [1.0, 1.0],
};

impl Ctx<'_> {
    fn gc_page(&mut self, page: &Page, size: [f32; 2]) {
        if page.movie {
            // Black beside the 4:3 movie, as the shell's own pages.
            self.quad(
                NONE,
                &Mat4::IDENTITY,
                &WINDOW,
                &Quad {
                    rect: [0.0, 0.0, size[0], size[1]],
                    uv: [0.0, 0.0, 1.0, 1.0],
                    color: [0.0, 0.0, 0.0, 1.0],
                    texture: "white",
                    additive: false,
                    shadow: false,
                    boxed: false,
                },
            );
            let centre = screen_at(size, Anchor::Centre);
            let full = [0.0, 0.0, 1.0, 1.0];
            let rect = [0.0, 0.0, 512.0, 448.0];
            self.sheet(&centre, rect, full, crate::shell_ps2::MOVIE_SHEET, 1.0);
        }
        for beam in &page.beams {
            self.gc_beam(beam);
        }
        for sprite in &page.sprites {
            let [x, y] = sprite.at;
            let h = sprite.half;
            self.quad(
                NONE,
                &Mat4::IDENTITY,
                &WINDOW,
                &Quad {
                    rect: [x - h, y - h, x + h, y + h],
                    uv: [0.0, 0.0, 1.0, 1.0],
                    color: color(sprite.rgb, sprite.alpha),
                    texture: &sprite.sheet,
                    additive: sprite.additive,
                    shadow: false,
                    boxed: false,
                },
            );
        }
        if page.chrome {
            self.gc_letterbox(size);
            let centre = screen_at(size, Anchor::Centre);
            if !page.title.is_empty() {
                let w = (self.text_width(&BODY, &page.title) + 2.0 * BAR_H).max(115.2);
                let y1 = LETTERBOX * 448.0 - BUTTON_PAD * 0.5;
                let rect = [256.0 - w * 0.5, y1 - BAR_H, 256.0 + w * 0.5, y1];
                self.bar_tinted(&centre, rect, TITLE_PIECES, ([255.0; 3], PIECE_ALPHA));
                self.text_in(&centre, &BODY, &page.title, rect, tint::TITLE);
            }
            if let Some(tabs) = &page.tabs {
                self.gc_tabs(tabs, size);
            }
            if let Some(player) = &page.player {
                self.gc_player(player, &centre);
            }
            if let Some(info) = &page.info {
                self.gc_info(info, &centre);
            }
            if let Some(notice) = &page.notice {
                let at = (256.0, INFO[1] - BODY.size - 4.0);
                self.text(&centre, &BODY, notice, at, HAlign::Center, tint::WARNING);
            }
        }
        if let Some(banner) = &page.banner {
            self.gc_banner(banner, size);
        }
        if let Some(popup) = &page.popup {
            match popup.style {
                PopupStyle::Dialog => self.gc_popup(popup, size, page.chrome),
                PopupStyle::Pause | PopupStyle::Left => self.gc_stack(popup, size),
            }
        }
        for help in &page.help {
            self.gc_help(help, size);
        }
    }

    fn gc_letterbox(&mut self, size: [f32; 2]) {
        let h = size[1] * LETTERBOX;
        for rect in [[0.0, 0.0, size[0], h], [0.0, size[1] - h, size[0], size[1]]] {
            self.quad(
                NONE,
                &Mat4::IDENTITY,
                &WINDOW,
                &Quad {
                    rect,
                    uv: [0.0, 0.0, 1.0, 1.0],
                    color: [0.0, 0.0, 0.0, 1.0],
                    texture: "white",
                    additive: false,
                    shadow: false,
                    boxed: false,
                },
            );
        }
    }

    /// A strip from `a` to `b`, `half` wide at each end, its texture's U
    /// running along it (V across), added to the frame.
    fn gc_beam(&mut self, beam: &Beam) {
        let (a, b) = (
            Vec3::new(beam.a[0], beam.a[1], 0.0),
            Vec3::new(beam.b[0], beam.b[1], 0.0),
        );
        let along = b - a;
        if along.length_squared() < 1.0e-4 {
            return;
        }
        let n = Vec3::new(-along.y, along.x, 0.0).normalize();
        let corners = [
            (a + n * beam.half[0], beam.u[0], 0.0),
            (b + n * beam.half[1], beam.u[1], 0.0),
            (b - n * beam.half[1], beam.u[1], 1.0),
            (a - n * beam.half[0], beam.u[0], 1.0),
        ];
        let first = self.out.indices.len() as u32;
        let base = self.out.verts.len() as u32;
        let col = color(beam.rgb, beam.alpha);
        for (p, u, v) in corners {
            self.out.verts.push(crate::hud_draw::HudVertex {
                pos: [p.x, p.y, 0.0],
                uv: [u, v],
                color: col,
            });
        }
        self.out
            .indices
            .extend([0, 1, 2, 0, 2, 3].map(|k| base + k));
        self.out.batch(&beam.sheet, true, false, first);
    }

    /// A pad button's icon at `rect` in `s`, or its key's name on a
    /// keyboard (the set has no art for L1, R1, Select or Square there).
    fn gc_button(&mut self, s: &Screen, rect: [f32; 4], button: PadButton, prompt: Option<Prompt>) {
        let icons = self.art.icons;
        let sheet = match (icons.set, prompt) {
            (_, Some(p)) => Some(icons.sheet(p)),
            (IconSet::KeyboardMouse, None) => None,
            (set, None) => Some(pad_sheet(set, button)),
        };
        match sheet {
            Some(sheet) => self.sheet(s, rect, [0.0, 0.0, 1.0, 1.0], sheet, 1.0),
            None => {
                let label = match button {
                    PadButton::L1 => "PgUp",
                    PadButton::R1 => "PgDn",
                    PadButton::Select => "Tab",
                    _ => "?",
                };
                let at = (
                    (rect[0] + rect[2]) * 0.5,
                    (rect[1] + rect[3] - LIST.size) * 0.5,
                );
                self.text(s, &LIST, label, at, HAlign::Center, tint::HELP);
            }
        }
    }

    fn gc_tabs(&mut self, tabs: &[String; 2], size: [f32; 2]) {
        // `[ours]` vertically on the title's row (`yTop`, where the console
        // hangs both, is not set by the disc's scripts). replace: a PS2
        // frame of the galaxy screen.
        let y0 = LETTERBOX * 448.0 - BUTTON_PAD * 0.5 - BAR_H;
        let flipped = [0.0, 1.0, 1.0, 0.0];
        for (k, label) in tabs.iter().enumerate() {
            let right = k == 1;
            let s = screen_at(size, if right { Anchor::Right } else { Anchor::Left });
            let x0 = if right {
                SAFE_X[1] - TAB_X - TAB_W
            } else {
                SAFE_X[0] + TAB_X
            };
            let rect = [x0, y0, x0 + TAB_W, y0 + BAR_H];
            let pieces = item_pieces(true);
            let h = BAR_H;
            let tint_bar = color([255.0; 3], PIECE_ALPHA);
            for (piece, r) in [
                (pieces[0], [rect[0], rect[1], rect[0] + h, rect[3]]),
                (pieces[1], [rect[0] + h, rect[1], rect[2] - h, rect[3]]),
                (pieces[2], [rect[2] - h, rect[1], rect[2], rect[3]]),
            ] {
                self.quad(
                    NONE,
                    &Mat4::IDENTITY,
                    &s,
                    &Quad {
                        rect: r,
                        uv: flipped,
                        color: tint_bar,
                        texture: piece,
                        additive: false,
                        shadow: false,
                        boxed: false,
                    },
                );
            }
            self.text_in(&s, &BODY, label, rect, tint::UNSELECTED);
            let ix = if right {
                SAFE_X[1] - TAB_ICON
            } else {
                SAFE_X[0]
            };
            let iy = y0 + BAR_H * 0.5 - TAB_ICON * 0.5;
            let icon = [ix, iy, ix + TAB_ICON, iy + TAB_ICON];
            let button = if right { PadButton::R1 } else { PadButton::L1 };
            self.gc_button(&s, icon, button, None);
            let a = s.map(Vec3::new(rect[0].min(icon[0]), icon[1], 0.0));
            let b = s.map(Vec3::new(rect[2].max(icon[2]), icon[3], 0.0));
            self.out.boxes.push((BOX_TAB + k, [a[0], a[1], b[0], b[1]]));
        }
    }

    fn gc_player(&mut self, p: &Player, s: &Screen) {
        let cx = 256.0;
        let [l, t, r, b] = SEAL;
        let rect = [cx + l, PLAYER_Y + t, cx + r, PLAYER_Y + b];
        self.sheet_tinted(s, rect, [0.0, 0.0, 1.0, 1.0], &p.seal, (p.seal_rgb, 0.7));
        let y = PLAYER_Y + (t + b) * 0.5 - BODY.size * 0.5;
        self.text(
            s,
            &BODY,
            &p.name,
            (cx - NAME_GAP, y),
            HAlign::Right,
            ([255.0; 3], 0.7),
        );
        self.text(
            s,
            &BODY,
            &p.credits,
            (cx + CREDITS_GAP, y),
            HAlign::Left,
            (p.credits_rgb, tint::TITLE.1),
        );
    }

    fn gc_info(&mut self, info: &Info, s: &Screen) {
        if info.caption.is_empty() && info.subcaption.is_empty() && info.text.is_empty() {
            return;
        }
        self.bordered(s, INFO);
        let x0 = 256.0 - INFO_TEXT_W * 0.5;
        let x1 = 256.0 + INFO_TEXT_W * 0.5;
        let top = INFO[1] + INFO_INSET;
        if !info.caption.is_empty() {
            let cap = self.ellipsized(&BODY, &info.caption, INFO_TEXT_W * 0.6);
            self.text(s, &BODY, &cap, (x0, top), HAlign::Left, info.caption_tint);
        }
        if !info.subcaption.is_empty() {
            let sub = self.ellipsized(&BODY, &info.subcaption, INFO_TEXT_W * 0.4);
            self.text(
                s,
                &BODY,
                &sub,
                (x1, top),
                HAlign::Right,
                info.subcaption_tint,
            );
        }
        let mut y = top + BODY.size + 5.0;
        let lines = ((0.2 * SAFE_H) / LIST.line) as usize;
        for line in self
            .wrapped(&LIST, &info.text, INFO_TEXT_W)
            .iter()
            .take(lines)
        {
            self.text(s, &LIST, line, (x0, y), HAlign::Left, tint::UNSELECTED);
            y += LIST.line;
        }
    }

    fn gc_help(&mut self, help: &Help, size: [f32; 2]) {
        let right = matches!(help.key, HelpKey::Misc | HelpKey::Accept);
        let line = match help.key {
            HelpKey::Misc | HelpKey::Misc2 => HELP_HIGH,
            HelpKey::Accept | HelpKey::Back => HELP_LOW,
        };
        let (button, prompt) = match help.key {
            HelpKey::Accept => (PadButton::South, Some(Prompt::Accept)),
            HelpKey::Back => (PadButton::North, Some(Prompt::Back)),
            HelpKey::Misc => (PadButton::West, Some(Prompt::Done)),
            HelpKey::Misc2 => (PadButton::Select, None),
        };
        let s = screen_at(size, if right { Anchor::Right } else { Anchor::Left });
        let anchor = if right { SAFE_X[1] } else { SAFE_X[0] };
        let ix = if right { anchor - ICON[0] } else { anchor };
        let top = line - ICON[1] * 0.5;
        let icon = [ix, top, ix + ICON[0], top + ICON[1]];
        self.gc_button(&s, icon, button, prompt);
        let (x, align) = if right {
            (anchor - LABEL_X, HAlign::Right)
        } else {
            (anchor + LABEL_X, HAlign::Left)
        };
        let at = (x, line - LABEL_RISE);
        self.text(&s, &BODY, &help.text, at, align, tint::HELP);
        let w = self.text_width(&BODY, &help.text);
        let (bx0, bx1) = if right {
            (x - w, ix + ICON[0])
        } else {
            (ix, x + w)
        };
        let a = s.map(Vec3::new(bx0, line - ICON[1], 0.0));
        let b = s.map(Vec3::new(bx1, line + ICON[1], 0.0));
        self.out
            .boxes
            .push((BOX_HELP + help.key.index(), [a[0], a[1], b[0], b[1]]));
    }

    fn gc_banner(&mut self, b: &Banner, size: [f32; 2]) {
        let s = screen_at(size, Anchor::Centre);
        let mid = 224.0;
        let rect = [256.0 - 128.0, mid - 64.0, 256.0 + 128.0, mid];
        self.sheet_tinted(&s, rect, b.uv, "ig_victory_defeat", (b.rgb, 1.0));
        for (k, line) in self.wrapped(&TITLE, &b.text, 300.0).iter().enumerate() {
            let at = (256.0, mid + TITLE.line * k as f32);
            self.text(&s, &TITLE, line, at, HAlign::Center, ([255.0; 3], 1.0));
        }
    }

    /// A vertical button stack as the shell lays one out
    /// ([`PopupStyle::Pause`], [`PopupStyle::Left`]).
    fn gc_stack(&mut self, popup: &Popup, size: [f32; 2]) {
        let left = popup.style == PopupStyle::Left;
        let s = screen_at(size, if left { Anchor::Left } else { Anchor::Centre });
        let widest = popup
            .rows
            .iter()
            .map(|r| self.text_width(&ITEM, &r.label))
            .fold(self.text_width(&TITLE, &popup.title), f32::max);
        let mut w = widest + crate::shell_ps2::BAR_PAD;
        let (pitch, centre_y) = if left {
            (ROW_PITCH, 0.5 * 448.0)
        } else {
            w = w.max(PAUSE_WIDTH);
            (ROW_H + PAUSE_SPACING, crate::shell_ps2::CONTAINER_Y)
        };
        let x0 = if left {
            crate::shell_ps2::LEFT_X
        } else {
            crate::shell_ps2::CENTRE_X - w * 0.5
        };
        let bars = popup.rows.len() + 1;
        let height = bars as f32 * pitch - (pitch - ROW_H);
        let top = centre_y - crate::shell_ps2::CENTRE_LIFT - height * 0.5;
        let bar = |k: usize| {
            let y = top + pitch * k as f32;
            [x0, y, x0 + w, y + ROW_H]
        };
        let title = crate::shell_ps2::FlashyRow {
            rect: bar(0),
            pieces: TITLE_PIECES,
            bar: ([255.0; 3], PIECE_ALPHA),
            text: &popup.title,
            style: tint::TITLE,
            font: &TITLE,
        };
        self.flashy_row(&s, &title, 10.0);
        let grey = ([crate::shell_ps2::UNFOCUSED_BAR; 3], tint::UNSELECTED.1);
        let n = popup.rows.len();
        for (k, row) in popup.rows.iter().enumerate() {
            let rect = bar(k + 1);
            let (bar_tint, style) = if !row.enabled {
                (grey, tint::DIMMED)
            } else if k == popup.focus {
                (([255.0; 3], popup.pulse), (tint::SELECTED.0, popup.pulse))
            } else {
                (grey, tint::UNSELECTED)
            };
            let fr = crate::shell_ps2::FlashyRow {
                rect,
                pieces: item_pieces(k + 1 == n),
                bar: bar_tint,
                text: &row.label,
                style,
                font: &ITEM,
            };
            self.flashy_row(&s, &fr, 10.0);
            let a = s.map(Vec3::new(rect[0], rect[1], 0.0));
            let b = s.map(Vec3::new(rect[2], rect[3], 0.0));
            self.out.boxes.push((BOX_ROW + k, [a[0], a[1], b[0], b[1]]));
        }
    }

    fn gc_popup(&mut self, popup: &Popup, size: [f32; 2], chrome: bool) {
        if chrome {
            self.spawn_veil(size);
        }
        let s = screen_at(size, Anchor::Centre);
        // A long list takes the small set on shorter bars (`[ours]`, so the
        // ten bonuses fit between the bars).
        let compact = popup.rows.len() > POPUP_FULL_ROWS;
        let (font, row_h, pitch) = if compact {
            (&BODY, COMPACT_ROW_H, COMPACT_PITCH)
        } else {
            (&ITEM, ROW_H, ROW_PITCH)
        };
        let safe_w = SAFE_X[1] - SAFE_X[0];
        let widest = popup
            .rows
            .iter()
            .map(|r| self.text_width(font, &r.label))
            .fold(self.text_width(&TITLE, &popup.title), f32::max);
        let w = (widest + crate::shell_ps2::BAR_PAD).min(safe_w);
        let x0 = crate::shell_ps2::CENTRE_X - w * 0.5;
        let bw = w.max(POPUP_BODY_W).min(safe_w);
        let lines: Vec<String> = popup
            .body
            .iter()
            .flat_map(|b| self.wrapped(&BODY, b, bw - 2.0 * BODY_INSET))
            .take(POPUP_BODY_LINES)
            .collect();
        let body_h = if lines.is_empty() {
            0.0
        } else {
            lines.len() as f32 * BODY.line + 2.0 * BODY_INSET + BODY_GAP
        };
        let n = popup.rows.len();
        let stack_h = ROW_PITCH + n as f32 * pitch - (pitch - row_h);
        let room = POPUP_AREA[1] - POPUP_AREA[0];
        let mut top = POPUP_AREA[0] + ((room - body_h - stack_h) * 0.5).max(0.0);
        // A dialog's text above its buttons, a list's description under it.
        let below = n > 2;
        let body_top = if below { top + stack_h + BODY_GAP } else { top };
        if !lines.is_empty() {
            let bx0 = crate::shell_ps2::CENTRE_X - bw * 0.5;
            let rect = [bx0, body_top, bx0 + bw, body_top + body_h - BODY_GAP];
            self.bordered(&s, rect);
            for (k, line) in lines.iter().enumerate() {
                let at = (
                    bx0 + BODY_INSET,
                    body_top + BODY_INSET + BODY.line * k as f32,
                );
                self.text(&s, &BODY, line, at, HAlign::Left, tint::BODY);
            }
            if !below {
                top += body_h;
            }
        }
        let title = crate::shell_ps2::FlashyRow {
            rect: [x0, top, x0 + w, top + ROW_H],
            pieces: TITLE_PIECES,
            bar: ([255.0; 3], PIECE_ALPHA),
            text: &popup.title,
            style: tint::TITLE,
            font: &TITLE,
        };
        self.flashy_row(&s, &title, 10.0);
        let grey = ([crate::shell_ps2::UNFOCUSED_BAR; 3], tint::UNSELECTED.1);
        for (k, row) in popup.rows.iter().enumerate() {
            let y = top + ROW_PITCH + pitch * k as f32;
            let rect = [x0, y, x0 + w, y + row_h];
            let (bar_tint, style) = if !row.enabled {
                (grey, tint::DIMMED)
            } else if k == popup.focus {
                (([255.0; 3], popup.pulse), (tint::SELECTED.0, popup.pulse))
            } else {
                (grey, tint::UNSELECTED)
            };
            let fr = crate::shell_ps2::FlashyRow {
                rect,
                pieces: item_pieces(k + 1 == n),
                bar: bar_tint,
                text: &row.label,
                style,
                font,
            };
            self.flashy_row(&s, &fr, 10.0);
            let a = s.map(Vec3::new(rect[0], rect[1], 0.0));
            let b = s.map(Vec3::new(rect[2], rect[3], 0.0));
            self.out.boxes.push((BOX_ROW + k, [a[0], a[1], b[0], b[1]]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_hud() -> Hud {
        let none = manifest::hud::HudLayout {
            name: "none".into(),
            nodes: vec![],
        };
        Hud::new(&none, &none)
    }

    #[test]
    fn help_boxes_round_trip() {
        for key in HelpKey::ALL {
            assert_eq!(HelpKey::from_box(BOX_HELP + key.index()), Some(key));
        }
        assert_eq!(HelpKey::from_box(BOX_ROW), None);
    }

    #[test]
    fn an_empty_page_draws_nothing() {
        let hud = empty_hud();
        let art = HudArt::default();
        let frame = draw(&hud, &art, &Page::default(), [1280.0, 720.0]);
        assert!(frame.verts.is_empty());
    }

    #[test]
    fn chrome_draws_both_letterbox_bars_across_the_window() {
        let hud = empty_hud();
        let art = HudArt::default();
        let page = Page {
            chrome: true,
            ..Page::default()
        };
        let frame = draw(&hud, &art, &page, [1280.0, 720.0]);
        assert_eq!(frame.verts.len(), 8);
        let ys: Vec<f32> = frame.verts.iter().map(|v| v.pos[1]).collect();
        assert!(ys.contains(&90.0) && ys.contains(&630.0));
        assert!(frame.verts.iter().all(|v| v.color == [0.0, 0.0, 0.0, 1.0]));
    }

    #[test]
    fn a_beam_is_one_quad_across_its_line() {
        let hud = empty_hud();
        let art = HudArt::default();
        let page = Page {
            beams: vec![Beam {
                sheet: "lane_selected".into(),
                a: [100.0, 100.0],
                b: [300.0, 100.0],
                half: [2.0, 4.0],
                u: [0.0, 1.0],
                rgb: [255.0; 3],
                alpha: 0.5,
            }],
            ..Page::default()
        };
        let frame = draw(&hud, &art, &page, [1280.0, 720.0]);
        assert_eq!(frame.verts.len(), 4);
        assert_eq!(frame.batches.len(), 1);
        assert!(frame.batches[0].additive);
        let ys: Vec<f32> = frame.verts.iter().map(|v| v.pos[1]).collect();
        assert_eq!(ys, vec![102.0, 104.0, 96.0, 98.0]);
    }
}
