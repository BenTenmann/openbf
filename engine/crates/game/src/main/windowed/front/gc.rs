//! The Galactic Conquest screens (`ifs_freeform_main` and the screens it
//! pushes), drawn natively by `ui::hud_draw::gc` over the `bf2_gal1` scene
//! (`front/gal.rs`): the campaign picker, the galaxy map with its fleet
//! cursor, and the popups (menu, battle, bonus, units, turn summary, help,
//! victory).
//!
//! The map follows `ifs_freeform_fleet` [V] (`ifs_freeform_fleet.luac` /
//! `ifs_freeform_main.luac`, function numbers are the chunks' prototypes):
//! - the cursor is a planet (`planetSelected`); Accept on one of the side's
//!   fleets picks it up (`SelectFleet`), the stick then picks its destination
//!   among the lanes from there (`planetNext`), Accept moves it and Back drops
//!   it; Accept on an owned planet without a fleet builds one when the side
//!   can (`IsValidBuild`); Square ends the turn, Select is Help, L1 / R1 the
//!   Bonus and Units tabs, L2 / R2 the zoom (f12-f18);
//! - the info window (fleet f9, main f10): the planet's name in its team's
//!   colour, the action, and the victory resources, planetary bonus and base
//!   name lines; "Fleet over <planet>" with the cost when a fleet can be
//!   built, its colour the credits' (yellow, red at 0.3 alpha when short);
//! - the overlay (main f24-f30): lanes as `lane_selected` beams (alpha 32,
//!   200 touching the cursor, 255 and scrolling 8 times along the planned
//!   move), each owned planet's faint 75-unit `planetgraphic_halo` and its
//!   `star_flare` (24 on a side's base, else 16, the team's colour at 128 and
//!   white at half the size), a neutral planet's 3-unit dot, the cursor's
//!   expanding `planetgraphic_cursor` (4 → 18 units a second, alpha
//!   224·(1 − t²)), the rollover's 12-unit one at 112, a base's 12-unit
//!   `seal_<side>` 16 units above it, and each fleet's outline in its team's
//!   colour under its white icon, 16 units, at ±10 / 4 / −8 from its planet
//!   (`Setup` f39 pc 112-148, in the planet's frame); all of it faded by the
//!   zoom's `renderAlpha`;
//! - the map's nodes are `planetDestination`'s (`ifs_freeform_init_cw` /
//!   `_gcw`): the planets and the deep-space waypoints, a waypoint drawn as a
//!   neutral planet with no info window (it has no team, fleet f9);
//! - the Bonus tab is the purchase screen (`ifs_freeform_purchase_tech`): the
//!   card ring (`front/gal.rs`) over the galaxy darkened by its 0.75 veil,
//!   the focused card's name, cost and text in the info window (f6), left /
//!   right turning the ring and stopping at its ends (f19, f20);
//! - the team colours (f16, f18): neutral white, the human side blue
//!   (32, 96, 255), the other red (255, 32, 32); both human (Versus), team 1
//!   blue.
//!
//! - the other screens follow theirs: End Turn opens `ifs_freeform_summary`
//!   (the overview, Accept ends the turn); a battle is `ifs_freeform_battle`
//!   (the planet's camera, its caption and description, Attack or Next);
//!   Start is `ifs_freeform_menu` (its pause stack over the bare galaxy:
//!   Resume, Save, Load, Quit); the Units tab is
//!   `ifs_freeform_purchase_unit`'s info window and tabs; the end is
//!   `ifs_freeform_end` (`ig_victory_defeat` in the winner's colour and its
//!   line); the campaign list is `ifs_sp_campaign`'s left stack over the
//!   shell movie.
//!
//! `[ours]`: the cursor and the carried fleet stay local (only orders are
//! sent to a multiplayer host); a pointer can click a planet, a help line, a
//! tab, a popup row or a card; Back with nothing carried opens the menu; the
//! side and player choices of the port's scenarios are further left stacks;
//! the tutorial is a text box over its button; Square settles a battle
//! unplayed; the Units screen's ring of animated soldiers is not built (its
//! info window and tabs are); a particle's `size` is taken as half its side,
//! as the port's particles are, and the card ring is projected with the
//! galaxy camera's lens (PROVISIONAL, measure: a PS2 frame of the galaxy and
//! purchase screens).

use std::collections::HashMap;
use std::path::Path;

use core::fmath::FloatExt;
use game::gc::saves::{self, GcSaveSummary};
use game::gc::scenarios::{is_waypoint, planet_by_id, SCENARIOS};
use game::gc::{
    GcAction, GcBattleKind, GcBonus, GcEra, GcFaction, GcPendingBattle, GcSeat, GcState,
    GcUnitClass, ALL_BONUSES, FLEET_COST, WIN_BATTLE_CREDITS,
};
use glam::{Mat4, Vec3, Vec4};
use render::Camera;
use ui::hud_draw::gc as page;
use ui::typography::{tint, Tint};

use super::gal::{card_pose, Carousel, CarouselCard, GcCameraRig, GcZoom};
use super::gc_units::{self, UnitRing, UnitSoldier};

/// Output emitted by one frame of the Galactic Conquest screen.
pub(in super::super) enum GcUiOutcome {
    None,
    CloseToShell,
    LaunchBattle(GcPendingBattle),
    /// In Multiplayer, send this action to the host, with the campaign
    /// revision it was made on ([`GcState::apply_for`]).
    MpAction {
        action: GcAction,
        seen: u64,
    },
    /// In Multiplayer, ask the host for this side (`None`: leave the
    /// campaign's seats).
    MpSeat(Option<GcFaction>),
}

/// One frame's input: the shell's menu edges (`game::kbm` bits), the pointer
/// in window pixels with whether it clicked (when it moved or clicked), and
/// the wheel.
#[derive(Clone, Copy, Debug, Default)]
pub(in super::super) struct GcInput {
    pub edges: u32,
    pub pointer: Option<([f32; 2], bool)>,
    pub wheel: f32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Keys {
    up: bool,
    down: bool,
    left: bool,
    right: bool,
    accept: bool,
    back: bool,
    start: bool,
    l1: bool,
    r1: bool,
    misc: bool,
    misc2: bool,
    zoom_in: bool,
    zoom_out: bool,
}

impl Keys {
    fn from_edges(e: u32) -> Keys {
        use game::kbm as k;
        let accept = e & 16 != 0;
        Keys {
            up: e & 1 != 0,
            down: e & 2 != 0,
            left: e & 4 != 0,
            right: e & 8 != 0,
            accept,
            back: e & 32 != 0,
            // Enter is both Accept and Start in the shell: Accept wins.
            start: e & 64 != 0 && !accept,
            l1: e & k::MENU_L1 != 0,
            r1: e & k::MENU_R1 != 0,
            misc: e & k::MENU_SQUARE != 0,
            misc2: e & k::MENU_MAP != 0,
            zoom_in: e & k::MENU_ZOOM_IN != 0,
            zoom_out: e & k::MENU_ZOOM_OUT != 0,
        }
    }

    fn press(&mut self, key: page::HelpKey) {
        match key {
            page::HelpKey::Accept => self.accept = true,
            page::HelpKey::Back => self.back = true,
            page::HelpKey::Misc => self.misc = true,
            page::HelpKey::Misc2 => self.misc2 = true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Popup {
    /// The scenario list and Load (`ifs_sp_campaign`).
    Picker,
    Side,
    Mode,
    /// A network guest picks the side they play (`ifs_freeform_sides`).
    Seat,
    Load,
    /// `ifs_freeform_menu` (Start).
    Menu,
    /// A battle waits (`ifs_freeform_battle`).
    Battle,
    /// This machine chooses a side's card for the battle
    /// (`ifs_freeform_battle_card`).
    Card(GcFaction),
    Bonus,
    Units,
    /// End Turn's overview (`ifs_freeform_summary`): Accept ends the turn.
    Summary,
    /// `Popup_Tutorial`'s pages (fleet f20).
    Help(usize),
    Victory,
}

/// The team colours (main f16) and the credits' (f18).
/// The Units screen's soldiers in their ring order (`ifs_purchase_unit_types`
/// in `ifs_freeform_purchase_unit` [V], main pc 9-18: soldier, assault,
/// sniper, engineer, officer, special, pilot, marine). `[ours]` The pilot
/// (owned from the start, cost 0) and the marine (cost 80, main pc 30-37) are
/// not GC unit classes in `game::gc` yet, so the ring stands six. replace:
/// `GcUnitClass` pilot and marine, and their battle rosters.
const ALL_UNITS: [GcUnitClass; 6] = [
    GcUnitClass::Soldier,
    GcUnitClass::Heavy,
    GcUnitClass::Sniper,
    GcUnitClass::Engineer,
    GcUnitClass::Officer,
    GcUnitClass::Special,
];

const WHITE: [f32; 3] = [255.0, 255.0, 255.0];
const BLUE: [f32; 3] = [32.0, 96.0, 255.0];
const RED: [f32; 3] = [255.0, 32.0, 32.0];
const CREDITS_YELLOW: [f32; 3] = [255.0, 255.0, 32.0];
/// Fleet icon slots and the seal, in the planet's frame (f39 pc 112-148).
const FLEET_SLOT: [Vec3; 2] = [Vec3::new(10.0, 4.0, -8.0), Vec3::new(-10.0, 4.0, -8.0)];
const SEAL_AT: Vec3 = Vec3::new(0.0, 16.0, 0.0);
/// How long a refused order's notice stays.
const NOTICE_SECONDS: f32 = 3.0;
/// The tutorial's pages (fleet f20).
const HELP_PAGES: usize = 7;

/// The Bonus screen's ring (`ifs_freeform_purchase_tech` main pc 0-37 [V]):
/// cards 0.25 rad apart, at radius 25 and the selected one at 29, the ring
/// turning in 0.5 s, a card pushing out in 0.6 s and flipping face up in
/// 0.5 s (unowned cards show their back, `ifs_purchase_tech_rotate`).
const RING_SPACING: f32 = 0.25;
const RING_RADIUS: f32 = 25.0;
const RING_RADIUS_SELECTED: f32 = 29.0;
const RING_TURN_SECONDS: f32 = 0.5;
const RING_SELECT_SECONDS: f32 = 0.6;
const RING_SPIN_SECONDS: f32 = 0.5;

/// `make_purchase_interpolator` (`ifs_freeform_purchase` f5 [V]): from
/// `start` to `finish` over `dur` seconds on a smoothstep.
#[derive(Clone, Copy, Debug)]
struct Ease {
    start: f32,
    finish: f32,
    left: f32,
    dur: f32,
}

impl Ease {
    fn at(v: f32) -> Ease {
        Ease {
            start: v,
            finish: v,
            left: 0.0,
            dur: 1.0,
        }
    }

    fn to(&mut self, v: f32, dur: f32) {
        if (v - self.finish).abs() > 1.0e-6 {
            self.start = self.value();
            self.finish = v;
            self.left = dur;
            self.dur = dur;
        }
    }

    fn step(&mut self, dt: f32) {
        self.left = (self.left - dt).fmax(0.0);
    }

    fn value(&self) -> f32 {
        if self.left <= 0.0 {
            return self.finish;
        }
        let x = self.left / self.dur;
        let s = x * x * (3.0 - 2.0 * x);
        self.finish * (1.0 - s) + self.start * s
    }
}

#[derive(Clone, Debug)]
struct Ring {
    offset: Ease,
    radius: Vec<Ease>,
    spin: Vec<Ease>,
}

/// State of the Galactic Conquest screen inside `FrontShell` (solo) or `Lobby` (MP).
pub(in super::super) struct GcScreen {
    /// `None` = the campaign picker; `Some` = the galaxy map.
    pub state: Option<GcState>,
    pub rig: GcCameraRig,
    popup: Option<Popup>,
    focus: usize,
    pick_scenario: usize,
    pick_faction: GcFaction,
    saves: Vec<GcSaveSummary>,
    /// `planetSelected`.
    cursor: Option<String>,
    /// `fleetSelected`.
    carrying: Option<u32>,
    /// `planetNext`.
    next: Option<String>,
    rollover: Option<String>,
    notice: Option<(String, f32)>,
    /// This machine's network slot (0: the host, or the only player); its
    /// seats in the campaign are its sides ([`GcState::side_of`]).
    pub local_slot: u8,
    /// This machine's player name, for the seat it takes.
    local_name: String,
    /// A guest asked for a side and waits for the host's answer.
    seat_asked: bool,
    /// The host started the waiting battle (once both sides chose).
    launch_sent: bool,
    pub mp_is_host: bool,
    /// True when opened from the Multiplayer Lobby.
    pub mp_session: bool,
    /// Planet entity matrices from `bf2_gal1` (the overlay's anchors).
    anchors: HashMap<String, Mat4>,
    /// Last frame's planets on screen: id, window point, pick radius.
    hits: Vec<(String, [f32; 2], f32)>,
    pulse: ui::shell_feel::Pulse,
    time: f32,
    texts: Option<manifest::hud::HudLocl>,
    ring: Option<Ring>,
    /// Last frame's cards on screen: index, window point, pick radius.
    card_hits: Vec<(usize, [f32; 2], f32)>,
    /// The Units screen's ring motion (offset and radii; no spin).
    unit_motion: Option<Ring>,
    /// The Units screen's soldiers, loaded for a side on first sight.
    pub units: Option<UnitRing>,
}

impl GcScreen {
    pub fn open_solo() -> Self {
        Self {
            state: None,
            rig: GcCameraRig::default(),
            popup: Some(Popup::Picker),
            focus: 0,
            pick_scenario: 0,
            pick_faction: GcFaction::Side0,
            saves: saves::list_saves_in(&saves::saves_dir()),
            cursor: None,
            carrying: None,
            next: None,
            rollover: None,
            notice: None,
            local_slot: 0,
            local_name: String::new(),
            seat_asked: false,
            launch_sent: false,
            mp_is_host: true,
            mp_session: false,
            anchors: HashMap::new(),
            hits: Vec::new(),
            pulse: ui::shell_feel::Pulse::BUTTON,
            time: 0.0,
            texts: None,
            ring: None,
            card_hits: Vec::new(),
            unit_motion: None,
            units: None,
        }
    }

    /// The network host's screen: it picks the scenario and its own side;
    /// the guests pick theirs once the campaign is up ([`Popup::Seat`]).
    pub fn open_mp_host(name: &str) -> Self {
        let mut s = Self::open_solo();
        s.local_name = name.to_owned();
        s.mp_is_host = true;
        s.mp_session = true;
        s
    }

    /// Create or update a network guest's copy of the host's campaign: the
    /// guest is `local_slot`, named `name`. A guest with no side is asked
    /// for one.
    pub fn sync_mp_guest(slot: &mut Option<Self>, state: GcState, local_slot: u8, name: &str) {
        let s = slot.get_or_insert_with(|| {
            let mut s = Self::open_solo();
            s.saves.clear();
            s.popup = None;
            s
        });
        let seated = state.is_seated(local_slot);
        s.state = Some(state);
        s.local_slot = local_slot;
        s.local_name = name.to_owned();
        s.mp_is_host = false;
        s.mp_session = true;
        if seated {
            s.seat_asked = false;
        }
        if matches!(
            s.popup,
            Some(Popup::Picker | Popup::Side | Popup::Mode | Popup::Load)
        ) {
            s.popup = None;
        }
        if !seated && !s.seat_asked && s.popup.is_none() {
            s.open(Popup::Seat);
        }
        s.validate_cursor();
    }

    pub fn from_active(state: GcState) -> Self {
        let mut s = Self::open_solo();
        s.begin(state);
        s
    }

    /// Dev mode: `OPENBF_GC_SCENARIO=<n>` opens a new solo campaign of
    /// scenario `n` straight away; `OPENBF_GC_ZOOM=1|2` starts its map at
    /// that level, `OPENBF_GC_POPUP=menu|bonus|units|help|summary|battle|
    /// victory|picker|seat|card` with that screen up (`seat`: as a network
    /// guest with no side; `card`: a battle's card choice), `OPENBF_GC_CARRY=1` with a fleet
    /// picked up (screen captures).
    pub fn dev_start() -> Option<Self> {
        if !game::dev::on() {
            return None;
        }
        let n: usize = std::env::var("OPENBF_GC_SCENARIO").ok()?.parse().ok()?;
        let mut s = Self::from_active(GcState::new(n, vec![GcSeat::local(GcFaction::Side0)], 1));
        match std::env::var("OPENBF_GC_ZOOM").ok().as_deref() {
            Some("1") => s.rig.set_zoom(GcZoom::Sector),
            Some("2") => s.rig.set_zoom(GcZoom::Planet),
            _ => {}
        }
        match std::env::var("OPENBF_GC_POPUP").ok().as_deref() {
            Some("menu") => s.popup = Some(Popup::Menu),
            Some("bonus") => s.popup = Some(Popup::Bonus),
            Some("units") => s.popup = Some(Popup::Units),
            Some("help") => s.popup = Some(Popup::Help(0)),
            Some("summary") => s.popup = Some(Popup::Summary),
            Some("victory") => {
                if let Some(st) = s.state.as_mut() {
                    st.winner = Some(GcFaction::Side0);
                }
                s.popup = Some(Popup::Victory);
            }
            Some(which @ ("battle" | "card")) => {
                if let Some(st) = s.state.as_mut() {
                    let side = st.active_faction;
                    if which == "card" {
                        st.owned_bonuses[side.index()] = vec![GcBonus::Leader, GcBonus::Garrison];
                        st.equipped_bonus[side.index()] = Some(GcBonus::Garrison);
                    }
                    let order = st.fleets.iter().filter(|f| f.owner == side).find_map(|f| {
                        st.valid_moves_for(f.id)
                            .into_iter()
                            .find(|p| {
                                st.planet_owner(p) == Some(side.opponent())
                                    || st.fleet_at(p, side.opponent()).is_some()
                            })
                            .map(|to| GcAction::MoveFleet {
                                fleet_id: f.id,
                                to_planet: to,
                            })
                    });
                    if let Some(order) = order {
                        let _ = st.apply_action(side, order);
                    }
                    if which == "card" {
                        s.rig.set_zoom(GcZoom::Planet);
                        s.popup = Some(Popup::Battle);
                        s.open_card(side);
                    }
                }
            }
            Some("picker") => {
                s.state = None;
                s.popup = Some(Popup::Picker);
            }
            // A network guest who has not picked a side yet.
            Some("seat") => {
                s.local_slot = 1;
                s.mp_session = true;
                s.mp_is_host = false;
                s.open(Popup::Seat);
            }
            _ => {}
        }
        if std::env::var_os("OPENBF_GC_CARRY").is_some() {
            if let Some(st) = &s.state {
                let side = st.active_faction;
                if let Some(f) = st.fleets.iter().find(|f| f.owner == side) {
                    s.cursor = Some(f.planet.clone());
                    s.carrying = Some(f.id);
                    s.next = st.valid_moves_for(f.id).into_iter().next();
                }
            }
        }
        Some(s)
    }

    pub fn refresh_saves(&mut self) {
        self.saves = saves::list_saves_in(&saves::saves_dir());
    }

    /// Install a campaign and put the cursor on one of the side's fleets.
    fn begin(&mut self, state: GcState) {
        self.state = Some(state);
        self.popup = None;
        self.focus = 0;
        self.cursor = None;
        self.carrying = None;
        self.next = None;
        self.rig = GcCameraRig::default();
        self.validate_cursor();
    }

    fn validate_cursor(&mut self) {
        let Some(st) = &self.state else {
            return;
        };
        if self
            .cursor
            .as_deref()
            .is_some_and(|c| st.owners.contains_key(c))
        {
            return;
        }
        let side = self.player_side(st);
        self.cursor = st
            .fleets_of(side)
            .first()
            .map(|f| f.planet.clone())
            .or_else(|| st.owners.keys().next().cloned());
    }

    /// The side the player strip shows (f31 `playerTeam`): the side this
    /// machine sits on, else (a shared screen, a watcher) whoever's turn it
    /// is.
    fn player_side(&self, st: &GcState) -> GcFaction {
        st.side_of(self.local_slot).unwrap_or(st.active_faction)
    }

    /// Whether this machine may move now: it sits on the side whose turn
    /// it is.
    fn local_can_act(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|st| st.may_act(self.local_slot))
    }

    /// `GetTeamColor` (main f16, f17): neutral white, this machine's side
    /// blue and the other red; at a shared screen, or for a watcher, team 1
    /// (Side0) blue.
    fn team_rgb(&self, st: &GcState, owner: Option<GcFaction>) -> [f32; 3] {
        side_rgb(
            st.side_of(self.local_slot).unwrap_or(GcFaction::Side0),
            owner,
        )
    }

    /// The Bonus screen's card ring this frame, when it is up.
    pub fn carousel(&self) -> Option<Carousel> {
        let ring = self
            .ring
            .as_ref()
            .filter(|_| self.popup == Some(Popup::Bonus))?;
        let st = self.state.as_ref()?;
        let side = self.player_side(st).index();
        let offset = ring.offset.value();
        let cards = ALL_BONUSES
            .iter()
            .enumerate()
            .map(|(k, b)| CarouselCard {
                model: b.shell_model(),
                a: k as f32 * RING_SPACING - offset,
                radius: ring.radius[k].value(),
                spin: ring.spin[k].value(),
            })
            .collect();
        let using = vec![st.equipped_bonus[side].map_or("gal_shell_empty", GcBonus::shell_model)];
        Some(Carousel { cards, using })
    }

    /// Whether the camera stands on the battle planet's camera entity.
    pub fn battle_camera(&self) -> bool {
        matches!(self.popup, Some(Popup::Battle | Popup::Card(_)))
    }

    /// The Units screen's soldiers this frame: the side's code, its classes
    /// in the ring's order (one per recruitable class) and where each stands.
    pub fn unit_ring(&self) -> Option<(String, Vec<String>, Vec<UnitSoldier>)> {
        let motion = self
            .unit_motion
            .as_ref()
            .filter(|_| self.popup == Some(Popup::Units))?;
        let st = self.state.as_ref()?;
        let side = self.player_side(st);
        let code = side.army_code(st.era).to_owned();
        let roster = game::roster::default_classes("bf2", &code).unwrap_or(&[]);
        let names: Vec<String> = ALL_UNITS
            .iter()
            .map(|u| {
                roster
                    .iter()
                    .find(|c| game::gc::GcUnitClass::from_bf2_class_name(c) == Some(*u))
                    .map_or_else(String::new, |c| (*c).to_owned())
            })
            .collect();
        let offset = motion.offset.value();
        let soldiers = ALL_UNITS
            .iter()
            .enumerate()
            .map(|(k, u)| UnitSoldier {
                class: k,
                a: k as f32 * gc_units::UNIT_SPACING - offset,
                radius: motion.radius[k].value(),
                owned: st.has_unit(side, *u),
            })
            .collect();
        Some((code, names, soldiers))
    }

    /// The galaxy's brightness under the purchase screens' 0.75 black veil
    /// (`ifs_freeform_purchase_tech` f31 [V]).
    pub fn scene_dim(&self) -> f32 {
        if matches!(self.popup, Some(Popup::Bonus | Popup::Units)) {
            0.25
        } else {
            1.0
        }
    }

    /// The ring's targets for the focused card and what the side owns.
    fn steer_ring(&mut self) {
        let Some(st) = self.state.as_ref() else {
            return;
        };
        if self.popup != Some(Popup::Bonus) {
            self.ring = None;
            return;
        }
        let side = self.player_side(st).index();
        let owned: Vec<bool> = ALL_BONUSES
            .iter()
            .map(|b| st.owned_bonuses[side].contains(b))
            .collect();
        let face = |own: bool| if own { 0.0 } else { -std::f32::consts::PI };
        let focus = self.focus;
        let ring = self.ring.get_or_insert_with(|| Ring {
            offset: Ease::at(focus as f32 * RING_SPACING),
            radius: (0..ALL_BONUSES.len())
                .map(|k| {
                    Ease::at(if k == focus {
                        RING_RADIUS_SELECTED
                    } else {
                        RING_RADIUS
                    })
                })
                .collect(),
            spin: owned.iter().map(|&o| Ease::at(face(o))).collect(),
        });
        ring.offset
            .to(focus as f32 * RING_SPACING, RING_TURN_SECONDS);
        for (k, (r, spin)) in ring.radius.iter_mut().zip(&mut ring.spin).enumerate() {
            let target = if k == focus {
                RING_RADIUS_SELECTED
            } else {
                RING_RADIUS
            };
            r.to(target, RING_SELECT_SECONDS);
            spin.to(face(owned[k]), RING_SPIN_SECONDS);
        }
    }

    /// The Units ring's targets for the focused class (f21-f23).
    fn steer_units(&mut self) {
        if self.popup != Some(Popup::Units) {
            self.unit_motion = None;
            return;
        }
        let focus = self.focus;
        let target = |k: usize| {
            if k == focus {
                gc_units::UNIT_RADIUS_SELECTED
            } else {
                gc_units::UNIT_RADIUS
            }
        };
        let m = self.unit_motion.get_or_insert_with(|| Ring {
            offset: Ease::at(focus as f32 * gc_units::UNIT_SPACING),
            radius: (0..ALL_UNITS.len()).map(|k| Ease::at(target(k))).collect(),
            spin: Vec::new(),
        });
        m.offset.to(
            focus as f32 * gc_units::UNIT_SPACING,
            gc_units::UNIT_TURN_SECONDS,
        );
        for (k, r) in m.radius.iter_mut().enumerate() {
            r.to(target(k), gc_units::UNIT_SELECT_SECONDS);
        }
    }

    fn advance_ring(&mut self, dt: f32) {
        if let Some(m) = self.unit_motion.as_mut() {
            m.offset.step(dt);
            m.radius.iter_mut().for_each(|e| e.step(dt));
        }
        if let Some(ring) = self.ring.as_mut() {
            ring.offset.step(dt);
            for e in ring.radius.iter_mut().chain(ring.spin.iter_mut()) {
                e.step(dt);
            }
        }
    }

    /// The planet the camera follows: the battle's, else the cursor's.
    pub fn focus_planet(&self) -> String {
        if let Some(st) = &self.state {
            if let Some(b) = &st.pending_battle {
                return b.planet.clone();
            }
        }
        self.cursor.clone().unwrap_or_else(|| "cor".to_owned())
    }

    /// The planet drawn behind the campaign picker.
    pub fn backdrop_planet(&self) -> &str {
        let k = if self.popup == Some(Popup::Picker) {
            self.focus
        } else {
            self.pick_scenario
        };
        let sc = &SCENARIOS[k.min(SCENARIOS.len() - 1)];
        sc.side0_planets.first().copied().unwrap_or("cor")
    }

    /// The planet entity matrices the overlay hangs from (once).
    pub fn wants_anchors(&self) -> bool {
        self.anchors.is_empty()
    }

    pub fn set_anchors(&mut self, anchors: HashMap<String, Mat4>) {
        self.anchors = anchors;
    }

    /// Save the current campaign to `openbf_data/gc_saves/`.
    pub fn autosave(&mut self) {
        let Some(st) = &self.state else {
            return;
        };
        match saves::save_to_dir(&saves::saves_dir(), &st.save_slot, st) {
            Ok(_) => self.refresh_saves(),
            Err(e) => self.say(format!("Autosave failed: {e:#}")),
        }
    }

    fn say(&mut self, text: String) {
        self.notice = Some((text, NOTICE_SECONDS));
    }

    /// Show `text` as a notice on the map (a network guest's refused move).
    pub fn notify(&mut self, text: String) {
        self.seat_asked = false;
        self.say(text);
    }

    /// The notice on the map now, if any.
    #[cfg(test)]
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_ref().map(|(t, _)| t.as_str())
    }

    // ---- text ---------------------------------------------------------------

    fn load_texts(&mut self, assets_dir: &Path) {
        if self.texts.is_none() {
            let path = assets_dir.join("common_bf2/locl/english.ron");
            self.texts = Some(
                pak::read_to_string(&path)
                    .ok()
                    .and_then(|t| ron::from_str(&t).ok())
                    .unwrap_or(manifest::hud::HudLocl {
                        language: String::new(),
                        entries: Vec::new(),
                    }),
            );
        }
    }

    /// The disc's text under `key`, else `fallback`.
    fn t(&self, key: &str, fallback: &str) -> String {
        self.texts
            .as_ref()
            .and_then(|l| l.get(manifest::hud::locl_key(key)))
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fallback.to_owned())
    }

    /// [`Self::t`] with its `%s0`, `%s1`… (and plain `%s`) filled.
    fn tf(&self, key: &str, fallback: &str, args: &[&str]) -> String {
        let mut s = self.t(key, fallback);
        for (i, a) in args.iter().enumerate() {
            s = s.replace(&format!("%s{i}"), a);
        }
        for a in args {
            s = s.replacen("%s", a, 1);
        }
        s
    }

    fn planet_name(&self, id: &str) -> String {
        match planet_by_id(id) {
            Some(p) => self.t(&format!("planetname.{id}"), p.name),
            None => "Deep Space".to_owned(),
        }
    }

    fn side_name(&self, era: GcEra, f: GcFaction) -> String {
        let code = f.army_code(era);
        self.t(&format!("common.sides.{code}.name"), f.display_name(era))
    }

    // ---- input ----------------------------------------------------------------

    /// One frame: the pointer against last frame's boxes (`boxes`, from the
    /// draw layer) and planets, then the keys.
    pub fn step(&mut self, input: &GcInput, boxes: &[(usize, [f32; 4])], dt: f32) -> GcUiOutcome {
        self.time += dt;
        if self
            .state
            .as_ref()
            .is_some_and(|st| st.pending_battle.is_none())
        {
            self.launch_sent = false;
        }
        self.pulse.advance(dt);
        if let Some((_, left)) = self.notice.as_mut() {
            *left -= dt;
            if *left <= 0.0 {
                self.notice = None;
            }
        }
        self.advance_ring(dt);
        let mut keys = Keys::from_edges(input.edges);
        let mut clicked_planet = None;
        if let Some((p, click)) = input.pointer {
            let inside =
                |r: &[f32; 4]| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3];
            let hit = boxes.iter().find(|(_, r)| inside(r)).map(|(id, _)| *id);
            match hit {
                Some(id) if page::HelpKey::from_box(id).is_some() => {
                    if click {
                        if let Some(key) = page::HelpKey::from_box(id) {
                            keys.press(key);
                        }
                    }
                }
                Some(id) if (page::BOX_ROW..page::BOX_TAB).contains(&id) => {
                    let k = id - page::BOX_ROW;
                    if self.row_enabled(k) {
                        self.focus = k;
                        keys.accept |= click;
                    }
                }
                Some(id) if id >= page::BOX_TAB => {
                    if click {
                        if id == page::BOX_TAB {
                            keys.l1 = true;
                        } else {
                            keys.r1 = true;
                        }
                    }
                }
                _ if self.popup == Some(Popup::Bonus) => {
                    let card = self
                        .card_hits
                        .iter()
                        .filter(|(_, at, r)| (at[0] - p[0]).hypot(at[1] - p[1]) <= *r)
                        .min_by(|a, b| {
                            let da = (a.1[0] - p[0]).hypot(a.1[1] - p[1]);
                            let db = (b.1[0] - p[0]).hypot(b.1[1] - p[1]);
                            da.total_cmp(&db)
                        })
                        .map(|(k, _, _)| *k);
                    if let (Some(k), true) = (card, click) {
                        if k == self.focus {
                            keys.accept = true;
                        } else {
                            self.focus = k;
                        }
                    }
                }
                _ if self.popup.is_none() => {
                    let over = self
                        .hits
                        .iter()
                        .filter(|(_, at, r)| (at[0] - p[0]).hypot(at[1] - p[1]) <= *r)
                        .min_by(|a, b| {
                            let da = (a.1[0] - p[0]).hypot(a.1[1] - p[1]);
                            let db = (b.1[0] - p[0]).hypot(b.1[1] - p[1]);
                            da.total_cmp(&db)
                        })
                        .map(|(id, _, _)| id.clone());
                    self.rollover = over.clone();
                    // Hovering a destination of the carried fleet plans it.
                    if let (Some(fid), Some(p), Some(st)) =
                        (self.carrying, over.as_ref(), self.state.as_ref())
                    {
                        if st.valid_moves_for(fid).contains(p) {
                            self.next = Some(p.clone());
                        }
                    }
                    if click {
                        clicked_planet = over;
                    }
                }
                _ => {}
            }
        }
        let out = if self.state.is_none() || self.popup.is_some() {
            self.step_popup(keys)
        } else {
            self.step_map(keys, input.wheel, clicked_planet)
        };
        self.steer_ring();
        self.steer_units();
        out
    }

    fn step_map(&mut self, keys: Keys, wheel: f32, clicked: Option<String>) -> GcUiOutcome {
        let mut out = GcUiOutcome::None;
        let Some(st) = self.state.as_ref() else {
            return out;
        };
        if st.winner.is_some() {
            self.open(Popup::Victory);
            return out;
        }
        if st.pending_battle.is_some() {
            self.carrying = None;
            self.next = None;
            self.rig.set_zoom(GcZoom::Planet);
            self.open(Popup::Battle);
            return out;
        }
        if keys.zoom_in || wheel > 0.5 {
            self.rig.zoom_in();
        } else if keys.zoom_out || wheel < -0.5 {
            self.rig.zoom_out();
        }
        if keys.start {
            self.open(Popup::Menu);
            return out;
        }
        if keys.misc2 {
            self.open(Popup::Help(0));
            return out;
        }
        if keys.l1 {
            self.open(Popup::Bonus);
            return out;
        }
        if keys.r1 {
            self.open(Popup::Units);
            return out;
        }
        let can_act = self.local_can_act();
        if let Some(pid) = clicked {
            self.click_planet(pid, can_act, &mut out);
            return out;
        }
        // The stick: the next planet that way on screen.
        let dir = [
            f32::from(keys.right) - f32::from(keys.left),
            f32::from(keys.down) - f32::from(keys.up),
        ];
        if dir != [0.0, 0.0] {
            if let Some(fid) = self.carrying {
                let moves = st.valid_moves_for(fid);
                let from = self.next.clone().or_else(|| self.cursor.clone());
                if let Some(p) = self.step_toward(from.as_deref(), dir, Some(&moves)) {
                    self.next = Some(p);
                }
            } else if let Some(p) = self.step_toward(self.cursor.as_deref(), dir, None) {
                self.cursor = Some(p);
            }
        }
        if keys.back {
            if self.carrying.take().is_some() {
                self.next = None;
            } else {
                self.open(Popup::Menu);
            }
            return out;
        }
        if !can_act {
            return out;
        }
        if keys.misc {
            self.end_turn();
            return out;
        }
        if keys.accept {
            self.accept_on_map(&mut out);
        }
        out
    }

    fn click_planet(&mut self, pid: String, can_act: bool, out: &mut GcUiOutcome) {
        let Some(st) = self.state.as_ref() else {
            return;
        };
        if let Some(fid) = self.carrying {
            if st.valid_moves_for(fid).contains(&pid) {
                self.next = Some(pid);
                if can_act {
                    self.accept_on_map(out);
                }
                return;
            }
            // `[ours]` a click on the carried fleet's own planet drops it.
            if self.cursor.as_deref() == Some(pid.as_str()) {
                self.carrying = None;
                self.next = None;
                return;
            }
        }
        let side = st.active_faction;
        let pick = st
            .fleet_at(&pid, side)
            .filter(|f| can_act && !f.moved_this_turn)
            .map(|f| f.id);
        // A click only selects: moving takes a click on a destination, and
        // building takes Accept (the Build line), never a second click.
        self.cursor = Some(pid);
        self.next = None;
        self.carrying = pick;
    }

    /// Accept on the map (fleet f17): move the carried fleet, pick one up,
    /// or build one.
    fn accept_on_map(&mut self, out: &mut GcUiOutcome) {
        let Some(st) = self.state.as_ref() else {
            return;
        };
        let side = st.active_faction;
        if let Some(fid) = self.carrying {
            if let Some(to) = self.next.clone() {
                self.carrying = None;
                self.next = None;
                let order = GcAction::MoveFleet {
                    fleet_id: fid,
                    to_planet: to.clone(),
                };
                if self.dispatch(order, out) {
                    self.cursor = Some(to);
                }
            }
            return;
        }
        let Some(cursor) = self.cursor.clone() else {
            return;
        };
        if let Some(f) = st.fleet_at(&cursor, side) {
            if f.moved_this_turn {
                self.say("That fleet has already moved this turn.".to_owned());
            } else {
                let fid = f.id;
                self.carrying = Some(fid);
                self.next = self.suggested_move(fid);
            }
        } else if st.can_build_fleet(side, &cursor) {
            self.dispatch(GcAction::BuildFleet { planet: cursor }, out);
        }
    }

    /// `GetSuggestedMove` stands in as the nearest destination on screen.
    fn suggested_move(&self, fid: u32) -> Option<String> {
        let st = self.state.as_ref()?;
        let from = self.screen_point(self.cursor.as_deref()?)?;
        st.valid_moves_for(fid)
            .into_iter()
            .filter_map(|p| self.screen_point(&p).map(|at| (p, at)))
            .min_by(|a, b| {
                let da = (a.1[0] - from[0]).hypot(a.1[1] - from[1]);
                let db = (b.1[0] - from[0]).hypot(b.1[1] - from[1]);
                da.total_cmp(&db)
            })
            .map(|(p, _)| p)
    }

    fn screen_point(&self, id: &str) -> Option<[f32; 2]> {
        self.hits
            .iter()
            .find(|(p, _, _)| p == id)
            .map(|(_, at, _)| *at)
    }

    /// The planet nearest `from` on screen in the direction `dir` (a cone of
    /// ±60°, nearer and straighter preferred), among `among` or every planet.
    fn step_toward(
        &self,
        from: Option<&str>,
        dir: [f32; 2],
        among: Option<&[String]>,
    ) -> Option<String> {
        let origin = from.and_then(|f| self.screen_point(f))?;
        let len = dir[0].hypot(dir[1]);
        let d = [dir[0] / len, dir[1] / len];
        self.hits
            .iter()
            .filter(|(p, _, _)| Some(p.as_str()) != from)
            .filter(|(p, _, _)| among.is_none_or(|a| a.contains(p)))
            .filter_map(|(p, at, _)| {
                let v = [at[0] - origin[0], at[1] - origin[1]];
                let dist = v[0].hypot(v[1]).fmax(1.0);
                let cos = (v[0] * d[0] + v[1] * d[1]) / dist;
                (cos > 0.5).then(|| (p.clone(), dist / (cos * cos)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(p, _)| p)
    }

    /// Square on the map (fleet f19): the summary screen, whose Accept ends
    /// the turn (summary f8: `NextTurn`) and whose Back returns (f5).
    fn end_turn(&mut self) {
        self.carrying = None;
        self.next = None;
        self.rig.set_zoom(GcZoom::Overview);
        self.open(Popup::Summary);
    }

    /// The summary's Accept: End Turn, or `[ours]` Keep Playing once this
    /// player has ended it and partners still play ([`GcState::ending`]).
    fn confirm_end_turn(&mut self, out: &mut GcUiOutcome) {
        self.popup = None;
        let action = if self.local_has_ended() {
            GcAction::KeepPlaying
        } else {
            GcAction::EndTurn
        };
        if self.dispatch(action, out) {
            self.validate_cursor();
        }
    }

    /// Whether this machine's player has ended the turn while partners on
    /// its side still play it.
    fn local_has_ended(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|st| st.has_ended(self.local_slot))
    }

    /// Apply a local action (or emit `MpAction` if we are a multiplayer
    /// guest); true when it was taken.
    fn dispatch(&mut self, action: GcAction, out: &mut GcUiOutcome) -> bool {
        let Some(st) = self.state.as_mut() else {
            return false;
        };
        if self.mp_session && !self.mp_is_host {
            *out = GcUiOutcome::MpAction {
                action,
                seen: st.revision,
            };
            return true;
        }
        let seen = st.revision;
        match st.apply_for(self.local_slot, seen, action) {
            Ok(()) => {
                if st.is_ai_turn() {
                    st.run_ai_turn();
                }
                if st.pending_battle.is_none() && self.rig.zoom == GcZoom::Planet {
                    self.rig.set_zoom(GcZoom::Overview);
                }
                self.autosave();
                true
            }
            Err(msg) => {
                self.say(msg);
                false
            }
        }
    }

    /// The first side of the waiting battle, attacker first (card f3), that
    /// this machine sits on and that has not chosen its card.
    fn card_side(&self, st: &GcState) -> Option<GcFaction> {
        let b = st.pending_battle.as_ref()?;
        [b.attacker, b.defender]
            .into_iter()
            .find(|&side| !b.ready[side.index()] && st.sits_on(self.local_slot, side))
    }

    /// The card choices of `side`: each card it holds once (in the card
    /// list's order), then none.
    fn card_rows(&self, side: GcFaction) -> Vec<Option<GcBonus>> {
        let Some(st) = &self.state else {
            return vec![None];
        };
        let owned = &st.owned_bonuses[side.index()];
        ALL_BONUSES
            .iter()
            .filter(|b| owned.contains(b))
            .map(|&b| Some(b))
            .chain(std::iter::once(None))
            .collect()
    }

    /// Open `side`'s card choice on its equipped card.
    fn open_card(&mut self, side: GcFaction) {
        self.open(Popup::Card(side));
        let equipped = self
            .state
            .as_ref()
            .and_then(|st| st.equipped_bonus[side.index()]);
        if let Some(k) = self
            .card_rows(side)
            .iter()
            .position(|c| *c == equipped && c.is_some())
        {
            self.focus = k;
        }
    }

    /// `[ours]` The host may settle a battle unplayed when the AI plays one
    /// of its sides; a battle between players is fought.
    fn may_auto_resolve(&self) -> bool {
        self.mp_is_host
            && self.state.as_ref().is_some_and(|st| {
                st.pending_battle.as_ref().is_some_and(|b| {
                    !(st.side_is_human(b.attacker) && st.side_is_human(b.defender))
                })
            })
    }

    /// Resume a saved campaign: hosted, its other players are away until
    /// they are in the lobby; alone, their sides are the AI's.
    fn resume(&mut self, mut state: GcState) {
        if self.mp_session {
            state.resume_hosted(&self.local_name);
        } else {
            state.resume_alone();
        }
        self.begin(state);
    }

    /// Who `side`'s move waits for: its players by name, its away players
    /// to return, or the side (the AI's).
    fn waiting_text(&self, st: &GcState, side: GcFaction) -> String {
        let named = |names: Vec<&str>| {
            names
                .into_iter()
                .filter(|n| !n.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let seated = named(st.seated_names(side));
        if !seated.is_empty() {
            format!("Waiting for {seated}")
        } else if st.side_waits(side) {
            format!("Waiting for {} to return", named(st.away_names(side)))
        } else {
            format!("Waiting for {}", self.side_name(st.era, side))
        }
    }

    /// `[ours]` What this player waits for once they have ended the turn:
    /// the partners still playing it.
    fn partners_text(&self, st: &GcState) -> String {
        let names: Vec<&str> = st
            .still_playing()
            .into_iter()
            .filter(|n| !n.is_empty())
            .collect();
        if names.is_empty() {
            "Waiting for your partners to end the turn".to_owned()
        } else {
            format!("Waiting for {} to end the turn", names.join(", "))
        }
    }

    /// A new campaign of the picked scenario with `seats`.
    fn start_campaign(&mut self, seats: Vec<GcSeat>) {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(42, |d| d.as_secs());
        self.begin(GcState::new(self.pick_scenario, seats, seed));
        self.autosave();
    }

    fn open(&mut self, popup: Popup) {
        if self.popup.as_ref() != Some(&popup) {
            self.popup = Some(popup);
            self.focus = 0;
            self.focus = self.first_enabled();
        }
    }

    fn first_enabled(&self) -> usize {
        (0..self.rows().len())
            .find(|&k| self.row_enabled(k))
            .unwrap_or(0)
    }

    fn row_enabled(&self, k: usize) -> bool {
        self.rows().get(k).is_some_and(|r| r.enabled)
    }

    fn step_popup(&mut self, keys: Keys) -> GcUiOutcome {
        let mut out = GcUiOutcome::None;
        let n = self.rows().len();
        if matches!(self.popup, Some(Popup::Bonus | Popup::Units)) {
            // The rings turn card by card and stop at their ends (purchase
            // screens f19, f20 and f14, f15).
            if (keys.left || keys.up) && self.focus > 0 {
                self.focus -= 1;
            } else if (keys.right || keys.down) && self.focus + 1 < n {
                self.focus += 1;
            }
        } else if n > 0 && (keys.up || keys.down) {
            let step = if keys.down { 1 } else { n - 1 };
            for _ in 0..n {
                self.focus = (self.focus + step) % n;
                if self.row_enabled(self.focus) {
                    break;
                }
            }
        }
        let Some(popup) = self.popup.clone() else {
            return out;
        };
        match popup {
            Popup::Picker => {
                if keys.back {
                    return GcUiOutcome::CloseToShell;
                }
                if keys.accept && self.row_enabled(self.focus) {
                    if self.focus < SCENARIOS.len() {
                        self.pick_scenario = self.focus;
                        self.open(Popup::Side);
                    } else {
                        self.refresh_saves();
                        self.open(Popup::Load);
                    }
                }
            }
            Popup::Side => {
                if keys.back {
                    self.open(Popup::Picker);
                    self.focus = self.pick_scenario;
                } else if keys.accept {
                    self.pick_faction = GcFaction::from_index(self.focus);
                    if self.mp_session {
                        // The guests pick their own sides.
                        self.start_campaign(vec![GcSeat {
                            slot: 0,
                            name: self.local_name.clone(),
                            side: self.pick_faction,
                        }]);
                    } else {
                        self.open(Popup::Mode);
                    }
                }
            }
            Popup::Seat => {
                if keys.back {
                    self.popup = None;
                } else if keys.accept {
                    let side = GcFaction::from_index(self.focus.min(1));
                    self.seat_asked = true;
                    self.popup = None;
                    return GcUiOutcome::MpSeat(Some(side));
                }
            }
            Popup::Mode => {
                if keys.back {
                    self.open(Popup::Side);
                } else if keys.accept {
                    // One player, or two sharing this screen (the picked
                    // side first).
                    let mut seats = vec![GcSeat::local(self.pick_faction)];
                    if self.focus == 1 {
                        seats.push(GcSeat::local(self.pick_faction.opponent()));
                    }
                    self.start_campaign(seats);
                }
            }
            Popup::Load => {
                if keys.back {
                    if self.state.is_some() {
                        self.open(Popup::Menu);
                    } else {
                        self.open(Popup::Picker);
                    }
                } else if keys.misc {
                    if let Some(s) = self.saves.get(self.focus) {
                        let _ = saves::delete_save(&s.path);
                        self.refresh_saves();
                        self.focus = self.focus.min(self.saves.len().saturating_sub(1));
                        if self.saves.is_empty() {
                            self.open(Popup::Picker);
                        }
                    }
                } else if keys.accept {
                    if let Some(s) = self.saves.get(self.focus) {
                        match saves::load_from_path(&s.path) {
                            Ok(loaded) => self.resume(loaded),
                            Err(e) => self.say(format!("Load failed: {e:#}")),
                        }
                    }
                }
            }
            Popup::Menu => {
                if keys.back || keys.start {
                    self.popup = None;
                } else if keys.accept {
                    match self.menu_rows().get(self.focus).copied() {
                        Some(MenuRow::Resume) => self.popup = None,
                        Some(MenuRow::Save) => {
                            self.autosave();
                            self.popup = None;
                            self.say("Campaign saved.".to_owned());
                        }
                        Some(MenuRow::Load) => {
                            self.refresh_saves();
                            if !self.saves.is_empty() {
                                self.open(Popup::Load);
                            }
                        }
                        Some(MenuRow::Quit) => {
                            self.autosave();
                            return GcUiOutcome::CloseToShell;
                        }
                        Some(MenuRow::Side) => self.open(Popup::Seat),
                        Some(MenuRow::HandToAi) => {
                            if let Some(st) = self.state.as_mut() {
                                st.hand_to_ai();
                                if st.is_ai_turn() {
                                    st.run_ai_turn();
                                }
                            }
                            self.autosave();
                            self.popup = None;
                        }
                        None => {}
                    }
                }
            }
            Popup::Battle => {
                let Some(st) = self.state.as_ref() else {
                    return out;
                };
                let Some(battle) = st.pending_battle.clone() else {
                    self.popup = None;
                    self.rig.set_zoom(GcZoom::Overview);
                    return out;
                };
                // Both sides have chosen: the host starts it (the console
                // enters the mission after the second card, f3 pc 29).
                let ready = st.battle_ready();
                if self.mp_is_host && ready && !self.launch_sent {
                    self.launch_sent = true;
                    return GcUiOutcome::LaunchBattle(battle);
                }
                let card_side = self.card_side(st);
                if keys.start || keys.back {
                    self.open(Popup::Menu);
                } else if keys.accept {
                    if let Some(side) = card_side {
                        // `ifs_freeform_battle` Attack / Next: the side's
                        // card, or none when it has none (card f0 pc 203).
                        if self.card_rows(side).len() > 1 {
                            self.open_card(side);
                        } else {
                            self.dispatch(GcAction::PlayCard { side, card: None }, &mut out);
                        }
                    } else if self.mp_is_host && ready {
                        // A start that failed, again.
                        return GcUiOutcome::LaunchBattle(battle);
                    }
                } else if keys.misc && self.may_auto_resolve() {
                    // `[ours]` the port can settle a battle without playing it.
                    self.popup = None;
                    self.dispatch(GcAction::AutoResolvePendingBattle, &mut out);
                    self.rig.set_zoom(GcZoom::Overview);
                    self.validate_cursor();
                }
            }
            Popup::Card(side) => {
                let still = self.state.as_ref().is_some_and(|st| {
                    st.pending_battle
                        .as_ref()
                        .is_some_and(|b| !b.ready[side.index()])
                });
                if !still || keys.back {
                    self.popup = Some(Popup::Battle);
                } else if keys.accept || keys.misc {
                    // Choose Bonus, or Skip (card f0: misc "skipbonus").
                    let card = if keys.misc {
                        None
                    } else {
                        self.card_rows(side).get(self.focus).copied().flatten()
                    };
                    self.popup = Some(Popup::Battle);
                    self.dispatch(GcAction::PlayCard { side, card }, &mut out);
                }
            }
            Popup::Bonus => {
                if keys.back || keys.l1 {
                    self.popup = None;
                } else if keys.r1 {
                    self.open(Popup::Units);
                } else if self.local_can_act() {
                    let b = ALL_BONUSES[self.focus.min(ALL_BONUSES.len() - 1)];
                    if keys.accept {
                        self.dispatch(GcAction::BuyBonus(b), &mut out);
                    } else if keys.misc {
                        if let Some(st) = self.state.as_ref() {
                            let side = st.active_faction.index();
                            let owned = st.owned_bonuses[side].contains(&b);
                            let equipped = st.equipped_bonus[side] == Some(b);
                            if equipped {
                                self.dispatch(GcAction::EquipBonus(None), &mut out);
                            } else if owned {
                                self.dispatch(GcAction::EquipBonus(Some(b)), &mut out);
                            }
                        }
                    }
                }
            }
            Popup::Units => {
                if keys.back || keys.r1 {
                    self.popup = None;
                } else if keys.l1 {
                    self.open(Popup::Bonus);
                } else if keys.accept && self.local_can_act() {
                    let u = ALL_UNITS[self.focus.min(ALL_UNITS.len() - 1)];
                    let have = self
                        .state
                        .as_ref()
                        .is_some_and(|st| st.has_unit(self.player_side(st), u));
                    if !have {
                        self.dispatch(GcAction::UnlockUnit(u), &mut out);
                    }
                }
            }
            Popup::Summary => {
                if keys.accept && self.local_can_act() {
                    self.confirm_end_turn(&mut out);
                } else if keys.back {
                    self.popup = None;
                }
            }
            Popup::Help(page) => {
                if keys.back || keys.misc2 {
                    self.popup = None;
                } else if keys.accept {
                    if page + 1 < HELP_PAGES {
                        self.popup = Some(Popup::Help(page + 1));
                    } else {
                        self.popup = None;
                    }
                }
            }
            Popup::Victory => {
                // `ifs_freeform_end` f3: the campaign is cleared and the
                // shell comes back.
                if keys.accept && self.mp_is_host {
                    return GcUiOutcome::CloseToShell;
                }
            }
        }
        out
    }

    /// `ifs_freeform_menu`'s rows (main pc 0-60, f3): Resume, Save, Load and
    /// Quit (Options `[ours]` not offered here; the shell has it).
    fn menu_rows(&self) -> Vec<MenuRow> {
        if self.mp_is_host {
            let waiting = self.state.as_ref().is_some_and(|st| {
                st.side_waits(GcFaction::Side0) || st.side_waits(GcFaction::Side1)
            });
            let mut rows = vec![MenuRow::Resume, MenuRow::Save, MenuRow::Load];
            if waiting {
                rows.push(MenuRow::HandToAi);
            }
            rows.push(MenuRow::Quit);
            rows
        } else {
            vec![MenuRow::Resume, MenuRow::Side]
        }
    }

    // ---- the page ---------------------------------------------------------------

    fn rows(&self) -> Vec<page::Row> {
        let row = |label: String, enabled: bool| page::Row { label, enabled };
        let Some(popup) = &self.popup else {
            return Vec::new();
        };
        match popup {
            // `ifs_sp_campaign`'s list: the scenarios and Load.
            Popup::Picker => SCENARIOS
                .iter()
                .map(|sc| row(sc.title.to_owned(), true))
                .chain(std::iter::once(row(
                    self.t("common.load", "Load Game"),
                    !self.saves.is_empty(),
                )))
                .collect(),
            Popup::Side => {
                let era = SCENARIOS[self.pick_scenario].era;
                [GcFaction::Side0, GcFaction::Side1]
                    .iter()
                    .map(|&f| row(self.side_name(era, f), true))
                    .collect()
            }
            Popup::Mode => ["Solo vs AI", "Hotseat 1v1"]
                .iter()
                .map(|l| row((*l).to_owned(), true))
                .collect(),
            // Each side with who sits on it, or the AI.
            Popup::Seat => {
                let Some(st) = &self.state else {
                    return Vec::new();
                };
                [GcFaction::Side0, GcFaction::Side1]
                    .iter()
                    .map(|&f| {
                        let names: Vec<String> = st
                            .seated_names(f)
                            .into_iter()
                            .map(|n| if n.is_empty() { "Player" } else { n }.to_owned())
                            .chain(st.away_names(f).into_iter().map(|n| format!("{n} away")))
                            .collect();
                        let who = if names.is_empty() {
                            "AI".to_owned()
                        } else {
                            names.join(", ")
                        };
                        row(format!("{}  ({who})", self.side_name(st.era, f)), true)
                    })
                    .collect()
            }
            Popup::Load => self
                .saves
                .iter()
                .map(|s| row(format!("{} - Turn {}", s.title, s.turn), true))
                .collect(),
            Popup::Menu => self
                .menu_rows()
                .into_iter()
                .map(|id| {
                    let label = match id {
                        MenuRow::Resume => self.t("common.resume", "Resume Game"),
                        MenuRow::Save => self.t("common.save", "Save Game"),
                        MenuRow::Load => self.t("common.load", "Load Game"),
                        MenuRow::Quit => self.t("common.quit", "Quit"),
                        MenuRow::Side => "Change Side".to_owned(),
                        MenuRow::HandToAi => "AI Plays for Away Players".to_owned(),
                    };
                    let enabled = id != MenuRow::Load || !self.saves.is_empty();
                    row(label, enabled)
                })
                .collect(),
            // The ring screens step through these (left / right).
            Popup::Bonus => ALL_BONUSES
                .iter()
                .map(|b| row(b.name().to_owned(), true))
                .collect(),
            Popup::Units => ALL_UNITS
                .iter()
                .map(|u| row(format!("{u:?}"), true))
                .collect(),
            Popup::Help(_) => vec![row(self.t("common.next", "Next"), true)],
            Popup::Card(side) => self
                .card_rows(*side)
                .into_iter()
                .map(|c| {
                    row(
                        c.map_or_else(|| "No Card".to_owned(), |b| b.name().to_owned()),
                        true,
                    )
                })
                .collect(),
            Popup::Battle | Popup::Summary | Popup::Victory => Vec::new(),
        }
    }

    /// The stack popups (the others are whole screens built in [`Self::page`]).
    fn popup_page(&self) -> Option<page::Popup> {
        let popup = self.popup.as_ref()?;
        let (title, body, style): (String, Vec<String>, page::PopupStyle) = match popup {
            Popup::Picker => (
                self.t("ifs.sp.meta", "Galactic Conquest"),
                Vec::new(),
                page::PopupStyle::Left,
            ),
            // `[ours]` the side and player choices of the port's scenarios.
            Popup::Side => (
                "Select a Side".to_owned(),
                Vec::new(),
                page::PopupStyle::Left,
            ),
            Popup::Mode => ("Players".to_owned(), Vec::new(), page::PopupStyle::Left),
            Popup::Seat => (
                "Choose Your Side".to_owned(),
                vec![
                    "Each side's players take its turns.".to_owned(),
                    "A side nobody picks is played by the AI.".to_owned(),
                ],
                page::PopupStyle::Dialog,
            ),
            Popup::Load => (
                self.t("common.load", "Load Game"),
                Vec::new(),
                page::PopupStyle::Left,
            ),
            Popup::Menu => (
                self.t("game.pause.title", "Game Menu"),
                Vec::new(),
                page::PopupStyle::Pause,
            ),
            Popup::Help(page) => {
                // The disc's page: its first line the title, `{OptionL}` /
                // `{OptionR}` the PC's arrow buttons (not drawn here).
                let key = format!("ifs.freeform.tutorial.{}", page + 1);
                let text = self
                    .t(&key, "")
                    .replace("{OptionL}", "")
                    .replace("{OptionR}", "");
                let mut lines = text.split('\n').map(|l| l.trim().to_owned());
                let title = lines
                    .next()
                    .filter(|l| !l.is_empty())
                    .unwrap_or_else(|| self.t("ifs.freeform.help", "Help"));
                (title, lines.collect(), page::PopupStyle::Dialog)
            }
            // `[ours]` The card list over the battle (the console stands its
            // cards in the interface scene); a shared screen names the side.
            Popup::Card(side) => {
                let choose = self.t("ifs.freeform.usecard", "Choose Bonus");
                let title = match self.state.as_ref() {
                    Some(st) if st.side_of(self.local_slot).is_none() => {
                        format!("{} - {choose}", self.side_name(st.era, *side))
                    }
                    _ => choose,
                };
                (title, Vec::new(), page::PopupStyle::Dialog)
            }
            Popup::Battle | Popup::Bonus | Popup::Units | Popup::Summary | Popup::Victory => {
                return None
            }
        };
        Some(page::Popup {
            title,
            body: body
                .into_iter()
                .filter(|l| !l.is_empty())
                .map(|l| menu_face_text(&l))
                .collect(),
            rows: self.rows(),
            focus: self.focus,
            pulse: self.pulse.alpha(),
            style,
        })
    }

    fn popup_help(&self) -> Vec<page::Help> {
        let help = |key, text: String| page::Help { key, text };
        let accept = self.t("common.accept", "Accept");
        let back = self.t("common.back", "Back");
        let host = self.mp_is_host;
        let can_act = self.local_can_act();
        match &self.popup {
            Some(Popup::Bonus) => {
                let mut v = vec![help(page::HelpKey::Back, back)];
                if can_act {
                    let research = self.t("ifs.freeform.purchase.tech.research", "Unlock");
                    v.push(help(page::HelpKey::Accept, research));
                    v.push(help(page::HelpKey::Misc, "Equip".to_owned()));
                }
                v
            }
            Some(Popup::Units) => {
                let mut v = vec![help(page::HelpKey::Back, back)];
                if can_act {
                    let recruit = self.t("ifs.freeform.purchase.military.recruit", "Recruit");
                    v.push(help(page::HelpKey::Accept, recruit));
                }
                v
            }
            Some(Popup::Load) => vec![
                help(page::HelpKey::Back, back),
                help(page::HelpKey::Accept, accept),
                help(page::HelpKey::Misc, self.t("common.delete", "Delete")),
            ],
            // `ifs_freeform_summary` f0: Accept "End Turn", Back hidden;
            // `[ours]` "Keep Playing" takes an ended turn back.
            Some(Popup::Summary) if can_act => vec![help(
                page::HelpKey::Accept,
                if self.local_has_ended() {
                    "Keep Playing".to_owned()
                } else {
                    self.t("ifs.freeform.newturn", "End Turn")
                },
            )],
            Some(Popup::Summary) => Vec::new(),
            // `ifs_freeform_battle` f0: Accept "Attack" for the attacker,
            // "Next" for the defender; `[ours]` Square settles it unplayed.
            // Only a machine with a side still to choose has Attack /
            // Next; the others wait for it.
            Some(Popup::Battle) => {
                let mut v = Vec::new();
                if let Some(st) = self.state.as_ref() {
                    let side = self.card_side(st);
                    let attacking = st
                        .pending_battle
                        .as_ref()
                        .is_some_and(|b| Some(b.attacker) == side);
                    if side.is_some() {
                        let label = if attacking {
                            self.t("ifs.freeform.attack", "Attack")
                        } else {
                            self.t("common.next", "Next")
                        };
                        v.push(help(page::HelpKey::Accept, label));
                    } else if host && st.battle_ready() {
                        v.push(help(
                            page::HelpKey::Accept,
                            self.t("ifs.freeform.attack", "Attack"),
                        ));
                    }
                }
                if self.may_auto_resolve() {
                    v.push(help(page::HelpKey::Misc, "Auto-Resolve".to_owned()));
                }
                v
            }
            Some(Popup::Card(_)) => vec![
                help(page::HelpKey::Back, back),
                help(
                    page::HelpKey::Accept,
                    self.t("ifs.freeform.pickbonus", "Choose Bonus"),
                ),
                help(
                    page::HelpKey::Misc,
                    self.t("ifs.freeform.skipbonus", "Skip"),
                ),
            ],
            Some(Popup::Victory) if !host => Vec::new(),
            Some(Popup::Victory) => vec![help(
                page::HelpKey::Accept,
                self.t("ifs.freeform.done", "Done"),
            )],
            Some(_) => vec![
                help(page::HelpKey::Back, back),
                help(page::HelpKey::Accept, accept),
            ],
            None => Vec::new(),
        }
    }

    /// The galaxy screen for this frame, its overlay projected with `cam`
    /// in a `size` window.
    pub fn page(
        &mut self,
        cam: &Camera,
        size: [f32; 2],
        player_name: &str,
        assets_dir: &Path,
    ) -> page::Page {
        self.load_texts(assets_dir);
        let Some(st) = self.state.clone() else {
            // `ifs_sp_campaign`: the left stack over the shell movie.
            self.hits.clear();
            return page::Page {
                popup: self.popup_page(),
                help: self.popup_help(),
                notice: self.notice.as_ref().map(|(n, _)| n.clone()),
                movie: true,
                ..page::Page::default()
            };
        };
        let mut pg = page::Page {
            chrome: true,
            title: self.t("ifs.freeform.navigation.move", "Move"),
            tabs: Some([
                self.t("ifs.freeform.navigation.bonus", "Bonus"),
                self.t("ifs.freeform.navigation.units", "Units"),
            ]),
            ..page::Page::default()
        };
        self.overlay(&st, cam, size, &mut pg);

        let side = self.player_side(&st);
        let code = side.army_code(st.era);
        let credits = st.credits[side.index()].to_string();
        // A shared screen's strip names the side whose turn it is.
        let name = if st.side_of(self.local_slot).is_none() || player_name.is_empty() {
            self.side_name(st.era, side)
        } else {
            player_name.to_owned()
        };
        pg.player = Some(page::Player {
            name,
            seal: format!("seal_{code}"),
            seal_rgb: self.team_rgb(&st, Some(side)),
            credits: self.tf("ifs.freeform.credits", "%s0 Credits", &[&credits]),
            credits_rgb: CREDITS_YELLOW,
        });

        let move_tab = self.t("ifs.freeform.navigation.move", "Move");
        match self.popup {
            Some(Popup::Bonus) => {
                // The purchase screen: the ring over the dimmed galaxy, no
                // map icons, the focused card in the info window (f6).
                pg.beams.clear();
                pg.sprites.clear();
                self.hits.clear();
                pg.title = self.t("ifs.freeform.navigation.bonus", "Bonus");
                pg.tabs = Some([move_tab, self.t("ifs.freeform.navigation.units", "Units")]);
                pg.info = Some(self.bonus_info(&st));
                pg.help = self.popup_help();
                self.pick_cards(cam, size);
            }
            Some(Popup::Units) => {
                // `ifs_freeform_purchase_unit` f2, f4: the focused class in
                // the info window; its tabs Bonus and Move.
                pg.beams.clear();
                pg.sprites.clear();
                self.hits.clear();
                pg.title = self.t("ifs.freeform.navigation.units", "Units");
                pg.tabs = Some([self.t("ifs.freeform.navigation.bonus", "Bonus"), move_tab]);
                pg.info = Some(self.unit_info(&st));
                pg.help = self.popup_help();
            }
            Some(Popup::Summary) => {
                // `ifs_freeform_summary` f0, f7: the common elements, the
                // planet and fleet icons (no lanes), the overview.
                pg.beams.clear();
                self.hits.clear();
                pg.title = self.t("ifs.freeform.summary.name", "Summary");
                pg.tabs = None;
                pg.info = Some(self.summary_info(&st));
                pg.help = self.popup_help();
            }
            Some(Popup::Battle | Popup::Card(_)) => {
                // `ifs_freeform_battle` f0: no title or player strip, the
                // battle in the info window; the card list instead of it
                // (the list reaches down to where the window stands).
                self.hits.clear();
                pg.title.clear();
                pg.tabs = None;
                pg.player = None;
                pg.info = if matches!(self.popup, Some(Popup::Card(_))) {
                    None
                } else {
                    self.battle_info(&st)
                };
                pg.popup = self.popup_page();
                pg.help = self.popup_help();
            }
            Some(Popup::Victory) => {
                // `ifs_freeform_end`: the banner alone.
                pg = page::Page {
                    banner: self.victory_banner(&st),
                    help: self.popup_help(),
                    ..page::Page::default()
                };
                self.hits.clear();
            }
            Some(Popup::Menu | Popup::Load | Popup::Side | Popup::Mode | Popup::Picker) => {
                // `ifs_freeform_menu` / `ifs_freeform_load`: their buttons
                // over the bare galaxy.
                pg = page::Page {
                    popup: self.popup_page(),
                    help: self.popup_help(),
                    ..page::Page::default()
                };
                self.hits.clear();
            }
            _ => {}
        }
        let whole_screen = matches!(
            self.popup,
            Some(
                Popup::Bonus
                    | Popup::Units
                    | Popup::Summary
                    | Popup::Battle
                    | Popup::Card(_)
                    | Popup::Victory
                    | Popup::Menu
                    | Popup::Load
                    | Popup::Side
                    | Popup::Mode
                    | Popup::Picker
            )
        );
        if whole_screen {
            // Built above.
        } else if self.popup.is_some() {
            pg.popup = self.popup_page();
            pg.help = self.popup_help();
        } else {
            let (info, accept) = self.info(&st);
            pg.info = info;
            let mut help = vec![page::Help {
                key: page::HelpKey::Misc2,
                text: self.t("ifs.freeform.help", "Help"),
            }];
            let can_act = self.local_can_act();
            if can_act {
                help.push(page::Help {
                    key: page::HelpKey::Misc,
                    text: self.t("ifs.freeform.endturn", "End Turn"),
                });
                if let Some(a) = accept {
                    help.push(page::Help {
                        key: page::HelpKey::Accept,
                        text: a,
                    });
                }
            }
            help.push(page::Help {
                key: page::HelpKey::Back,
                text: if self.carrying.is_some() {
                    self.t("ifs.freeform.fleet.deselect", "Deselect")
                } else {
                    self.t("common.back", "Back")
                },
            });
            pg.help = help;
            if !can_act && st.winner.is_none() {
                pg.notice = Some(self.waiting_text(&st, st.active_faction));
            } else if st.has_ended(self.local_slot) {
                pg.notice = Some(self.partners_text(&st));
            }
        }
        if let Some((n, _)) = &self.notice {
            pg.notice = Some(n.clone());
        }
        pg
    }

    /// `ifs_freeform_summary` f0: "Galaxy Overview:" in the side's colour,
    /// the planets it holds of the campaign's and its fleets.
    fn summary_info(&self, st: &GcState) -> page::Info {
        let side = self.player_side(st);
        let owned = st.planet_count(side).to_string();
        let total = st.owners.len().to_string();
        let fleets = st.fleets_of(side).len().to_string();
        let planets = self.tf(
            "ifs.freeform.overview.planetsowned",
            "Planets Controlled: %s / %s",
            &[&owned, &total],
        );
        let deployed = self.tf(
            "ifs.freeform.overview.fleetsowned",
            "Fleets Deployed: %s",
            &[&fleets],
        );
        page::Info {
            caption: self.t("ifs.freeform.overview.name", "Galaxy Overview:"),
            caption_tint: (self.team_rgb(st, Some(side)), tint::TITLE.1),
            subcaption: String::new(),
            subcaption_tint: tint::UNSELECTED,
            text: menu_face_text(&format!("{}\n{}", planets.trim(), deployed.trim())),
        }
    }

    /// `ifs_freeform_battle` f0: "Space Battle" away from a planet; at one,
    /// "Space Battle over" it when a fleet defends, else "Battle on" it, over
    /// the planet's own description.
    fn battle_info(&self, st: &GcState) -> Option<page::Info> {
        let b = st.pending_battle.as_ref()?;
        let name = self.planet_name(&b.planet);
        let (caption, text) = if is_waypoint(&b.planet) {
            (
                self.t("ifs.freeform.spacebattle", "Space Battle"),
                String::new(),
            )
        } else {
            let desc = self.t(&format!("ifs.freeform.planetdesc.{}", b.planet), "");
            let caption = match b.kind {
                GcBattleKind::Space => {
                    self.tf("ifs.freeform.fleetbattle", "Space Battle over %s", &[&name])
                }
                GcBattleKind::Ground => {
                    self.tf("ifs.freeform.planetbattle", "Battle on %s", &[&name])
                }
            };
            (caption, desc)
        };
        // `[ours]` Each side's card on a line of its own, as the console's
        // voice calls it (card f4 `bonus_played_%s_them`), or that it is
        // still choosing; the planet's description below.
        let card = |side: GcFaction| {
            let status = match (b.ready[side.index()], b.bonuses[side.index()]) {
                (false, _) if st.side_waits(side) => {
                    format!("waiting for {} to return", st.away_names(side).join(", "))
                }
                (false, _) => "choosing a card".to_owned(),
                (true, Some(c)) => c.name().to_owned(),
                (true, None) => "no card".to_owned(),
            };
            format!("{}: {status}", self.side_name(st.era, side))
        };
        let cards = format!("{}\n{}", card(b.attacker), card(b.defender));
        let text = if text.is_empty() {
            cards
        } else {
            format!("{cards}\n{text}")
        };
        Some(page::Info {
            caption,
            caption_tint: (self.team_rgb(st, Some(b.attacker)), tint::TITLE.1),
            subcaption: String::new(),
            subcaption_tint: tint::UNSELECTED,
            text,
        })
    }

    /// `ifs_freeform_end` f0: the Victory half for the player's side, the
    /// Defeat half otherwise, in the winner's colour, and its line.
    fn victory_banner(&self, st: &GcState) -> Option<page::Banner> {
        let winner = st.winner?;
        let won = winner == self.player_side(st);
        let code = winner.army_code(st.era);
        let fallback = format!(
            "{} has conquered the galaxy!",
            self.side_name(st.era, winner)
        );
        Some(page::Banner {
            uv: if won {
                [0.0, 0.0, 1.0, 0.5]
            } else {
                [0.0, 0.5, 1.0, 1.0]
            },
            rgb: self.team_rgb(st, Some(winner)),
            text: self.t(&format!("ifs.freeform.victory.{code}"), &fallback),
        })
    }

    /// `ifs_freeform_purchase_unit` f2: the class's name, "Recruited" or its
    /// cost in the credits' colour, and the side's line for it.
    fn unit_info(&self, st: &GcState) -> page::Info {
        let side = self.player_side(st);
        let u = ALL_UNITS[self.focus.min(ALL_UNITS.len() - 1)];
        let (sub, style): (String, Tint) = if st.has_unit(side, u) {
            (
                self.t("ifs.freeform.purchase.military.recruited", "Recruited"),
                (tint::UNSELECTED.0, 0.3),
            )
        } else {
            let enough = st.credits[side.index()] >= u.cost();
            let cost = u.cost().to_string();
            (
                self.tf("ifs.freeform.credits", "%s0 Credits", &[&cost]),
                if enough {
                    (CREDITS_YELLOW, tint::TITLE.1)
                } else {
                    (RED, 0.3)
                },
            )
        };
        let kind = match u {
            game::gc::GcUnitClass::Soldier => "soldier",
            game::gc::GcUnitClass::Heavy => "assault",
            game::gc::GcUnitClass::Engineer => "engineer",
            game::gc::GcUnitClass::Sniper => "sniper",
            game::gc::GcUnitClass::Officer => "officer",
            game::gc::GcUnitClass::Special => "special",
        };
        let code = side.army_code(st.era);
        page::Info {
            caption: u.label(side, st.era).to_owned(),
            caption_tint: tint::TITLE,
            subcaption: sub,
            subcaption_tint: style,
            text: self.t(
                &format!("ifs.freeform.purchase.military.sides.{code}.{kind}"),
                "",
            ),
        }
    }

    /// The focused card in the info window (`ifs_freeform_purchase_tech` f6
    /// [V]): its name, its cost in the credits' colour (red at 0.3 when
    /// short) and its description.
    fn bonus_info(&self, st: &GcState) -> page::Info {
        let side = self.player_side(st).index();
        let b = ALL_BONUSES[self.focus.min(ALL_BONUSES.len() - 1)];
        let enough = st.credits[side] >= b.cost();
        let style: Tint = if enough {
            (CREDITS_YELLOW, tint::TITLE.1)
        } else {
            (RED, 0.3)
        };
        let count = st.owned_bonuses[side].iter().filter(|x| **x == b).count();
        let mut text = b.description().to_owned();
        if st.equipped_bonus[side] == Some(b) {
            text.push_str("\nEquipped for the next battle.");
        } else if count > 0 {
            text.push_str(&format!("\nOwned: {count}"));
        }
        let cost = b.cost().to_string();
        page::Info {
            caption: b.name().to_owned(),
            caption_tint: tint::TITLE,
            subcaption: self.tf("ifs.freeform.credits", "%s0 Credits", &[&cost]),
            subcaption_tint: style,
            text,
        }
    }

    /// The ring's cards on screen this frame, for the pointer.
    fn pick_cards(&mut self, cam: &Camera, size: [f32; 2]) {
        self.card_hits.clear();
        let Some(ring) = self.carousel() else {
            return;
        };
        let aspect = (size[0] / size[1].fmax(1.0)).fmax(0.1);
        let vp = cam.view_proj(aspect);
        let focal = size[1] * 0.5 / (cam.fov_y * 0.5).tan();
        let (fwd, right) = (cam.forward(), cam.right());
        let up = right.cross(fwd);
        for (k, c) in ring.cards.iter().enumerate() {
            let (at, _, alpha) = card_pose(c);
            if alpha <= 0.2 {
                continue;
            }
            let w = cam.position + right * at.x + up * at.y - fwd * at.z;
            let clip = vp * Vec4::new(w.x, w.y, w.z, 1.0);
            if clip.w <= cam.near {
                continue;
            }
            let p = [
                (clip.x / clip.w * 0.5 + 0.5) * size[0],
                (0.5 - clip.y / clip.w * 0.5) * size[1],
            ];
            self.card_hits.push((k, p, 3.0 * focal / clip.w));
        }
    }

    /// The info window's lines for an owned planet (main f10).
    fn planet_text(&self, st: &GcState, pid: &str) -> String {
        let Some(owner) = st.planet_owner(pid) else {
            return String::new();
        };
        let win = WIN_BATTLE_CREDITS.to_string();
        let turn = planet_by_id(pid).map_or(0, |p| p.income).to_string();
        let mut lines = vec![
            self.tf(
                "ifs.freeform.victorycredits",
                "Victory Resources: %s0 Credits",
                &[&win],
            ),
            self.tf(
                "ifs.freeform.turncredits",
                "Planetary Bonus: %s0 Credits",
                &[&turn],
            ),
        ];
        if base_of(st.era, owner) == pid {
            let code = owner.army_code(st.era);
            lines.push(self.t(&format!("ifs.freeform.base.{code}"), ""));
        }
        lines.join("\n")
    }

    fn planet_info(&self, st: &GcState, pid: &str) -> page::Info {
        page::Info {
            caption: self.planet_name(pid),
            caption_tint: (self.team_rgb(st, st.planet_owner(pid)), tint::TITLE.1),
            subcaption: String::new(),
            subcaption_tint: tint::UNSELECTED,
            text: self.planet_text(st, pid),
        }
    }

    /// The info window and the Accept line's label (fleet f9).
    fn info(&self, st: &GcState) -> (Option<page::Info>, Option<String>) {
        let side = st.active_faction;
        if self.carrying.is_some() {
            let Some(next) = &self.next else {
                return (None, None);
            };
            let accept = Some(self.t("ifs.freeform.fleet.move", "Move"));
            // A waypoint has no team and shows no window (fleet f9 pc
            // 46-50, 83-91: a neutral planet's team 0 is still a team).
            let info = (!is_waypoint(next)).then(|| self.planet_info(st, next));
            return (info, accept);
        }
        let Some(cursor) = &self.cursor else {
            return (None, None);
        };
        if let Some(f) = st.fleet_at(cursor, side) {
            let accept =
                (!f.moved_this_turn).then(|| self.t("ifs.freeform.fleet.select", "Select"));
            let info = (!is_waypoint(cursor)).then(|| self.planet_info(st, cursor));
            return (info, accept);
        }
        let buildable = st.can_build_fleet(side, cursor);
        if buildable {
            let enough = st.credits[side.index()] >= FLEET_COST;
            let style: Tint = if enough {
                (CREDITS_YELLOW, tint::TITLE.1)
            } else {
                (RED, 0.3)
            };
            let name = self.planet_name(cursor);
            let cost = FLEET_COST.to_string();
            let info = page::Info {
                caption: self.tf("ifs.freeform.fleet.build", "Fleet over %s", &[&name]),
                caption_tint: style,
                subcaption: self.tf("ifs.freeform.credits", "%s0 Credits", &[&cost]),
                subcaption_tint: style,
                text: self.t(
                    "ifs.freeform.fleet.desc",
                    "Fleets can be built and used to invade or fortify planets.",
                ),
            };
            let accept = self.t("ifs.freeform.purchase.navy.fleet", "Build");
            return (Some(info), Some(accept));
        }
        if is_waypoint(cursor) {
            return (None, None);
        }
        (Some(self.planet_info(st, cursor)), None)
    }

    /// The map's lanes, planet sprites and fleet icons (module doc), and the
    /// planets' pick points for the pointer.
    fn overlay(&mut self, st: &GcState, cam: &Camera, size: [f32; 2], pg: &mut page::Page) {
        self.hits.clear();
        let alpha = self.rig.render_alpha();
        let aspect = (size[0] / size[1].fmax(1.0)).fmax(0.1);
        let vp = cam.view_proj(aspect);
        let focal = size[1] * 0.5 / (cam.fov_y * 0.5).tan();
        let near = cam.near;
        let project = |w: Vec3| -> Option<([f32; 2], f32)> {
            let c = vp * Vec4::new(w.x, w.y, w.z, 1.0);
            if c.w <= near {
                return None;
            }
            let (x, y) = (c.x / c.w, c.y / c.w);
            Some(([(x * 0.5 + 0.5) * size[0], (0.5 - y * 0.5) * size[1]], c.w))
        };
        let px = |units: f32, w: f32| units * focal / w;
        let nodes = map_nodes(st);
        let anchors = &self.anchors;
        let matrix = |id: &str| -> Mat4 {
            anchors.get(id).copied().unwrap_or_else(|| {
                let at = planet_by_id(id).map_or(Vec3::ZERO, |p| Vec3::from(p.pos_3d));
                Mat4::from_translation(at)
            })
        };
        let mut hits = Vec::new();
        for &id in &nodes {
            if let Some((at, w)) = project(matrix(id).w_axis.truncate()) {
                hits.push((id.to_owned(), at, px(12.0, w).fmax(14.0)));
            }
        }
        // A fleet's icon picks its planet too (after the planets, so a
        // planet's own point is the one `screen_point` finds).
        for f in &st.fleets {
            let slot = usize::from(f.owner == GcFaction::Side1);
            if let Some((at, w)) = project(matrix(&f.planet).transform_point3(FLEET_SLOT[slot])) {
                hits.push((f.planet.clone(), at, px(16.0, w).fmax(14.0)));
            }
        }
        if alpha > 0.0 {
            self.overlay_sprites(st, &project, &px, &matrix, alpha, pg);
        } else {
            hits.clear();
        }
        self.hits = hits;
    }

    #[allow(clippy::too_many_arguments)]
    fn overlay_sprites(
        &self,
        st: &GcState,
        project: &dyn Fn(Vec3) -> Option<([f32; 2], f32)>,
        px: &dyn Fn(f32, f32) -> f32,
        matrix: &dyn Fn(&str) -> Mat4,
        a: f32,
        pg: &mut page::Page,
    ) {
        let nodes = map_nodes(st);
        let frac = self.time.fract();
        let cursor = self.cursor.as_deref();
        let next = self.carrying.and(self.next.as_deref());

        // Lanes (f24).
        for (from, n) in st.lanes() {
            {
                let (pa, pb) = (matrix(from).w_axis.truncate(), matrix(n).w_axis.truncate());
                let (Some((sa, wa)), Some((sb, wb))) = (project(pa), project(pb)) else {
                    continue;
                };
                let touches = cursor == Some(from) || cursor == Some(n);
                let planned = touches && (next == Some(from) || next == Some(n));
                let (lane_alpha, u) = if planned {
                    let off = if cursor == Some(from) {
                        -2.0 * self.time
                    } else {
                        2.0 * self.time
                    };
                    let off = off - off.floor();
                    (255.0, [off, off + 8.0])
                } else if touches {
                    (200.0, [0.0, 1.0])
                } else {
                    (32.0, [0.0, 1.0])
                };
                pg.beams.push(page::Beam {
                    sheet: "lane_selected".to_owned(),
                    a: sa,
                    b: sb,
                    half: [px(1.0, wa).fmax(0.75), px(1.0, wb).fmax(0.75)],
                    u,
                    rgb: WHITE,
                    alpha: lane_alpha / 255.0 * a,
                });
            }
        }

        let sprite =
            |sheet: &str, at: [f32; 2], half: f32, rgb: [f32; 3], alpha: f32, add: bool| {
                page::Sprite {
                    sheet: sheet.to_owned(),
                    at,
                    half,
                    rgb,
                    alpha: (alpha / 255.0).clamp(0.0, 1.0),
                    additive: add,
                }
            };
        // Rollover (f25).
        if let Some(r) = self.rollover.as_deref().filter(|r| Some(*r) != cursor) {
            if let Some((at, w)) = project(matrix(r).w_axis.truncate()) {
                let rgb = self.team_rgb(st, st.planet_owner(r));
                let s = sprite(
                    "planetgraphic_cursor",
                    at,
                    px(12.0, w),
                    rgb,
                    112.0 * a,
                    true,
                );
                pg.sprites.push(s);
            }
        }
        // Planet icons (f26): every node of `planetDestination`, a waypoint
        // as a neutral planet.
        for &id in &nodes {
            let m = matrix(id);
            let Some((at, w)) = project(m.w_axis.truncate()) else {
                continue;
            };
            let owner = st.planet_owner(id);
            let rgb = self.team_rgb(st, owner);
            let (halo, halo_a) = if owner.is_some() {
                (75.0, 20.0)
            } else {
                (3.0, 192.0)
            };
            pg.sprites.push(sprite(
                "planetgraphic_halo",
                at,
                px(halo, w),
                rgb,
                halo_a * a,
                true,
            ));
            if cursor == Some(id) {
                let ring = 4.0 + 14.0 * frac;
                let ring_a = 224.0 * (1.0 - frac * frac) * a;
                let s = sprite("planetgraphic_cursor", at, px(ring, w), rgb, ring_a, true);
                pg.sprites.push(s);
            }
            if let Some(owner) = owner {
                let base = base_of(st.era, owner) == id;
                let flare = if base { 24.0 } else { 16.0 };
                pg.sprites
                    .push(sprite("star_flare", at, px(flare, w), rgb, 128.0 * a, true));
                pg.sprites.push(sprite(
                    "star_flare",
                    at,
                    px(flare * 0.5, w),
                    WHITE,
                    255.0 * a,
                    true,
                ));
                if base {
                    if let Some((sat, sw)) = project(m.transform_point3(SEAL_AT)) {
                        let seal = format!("seal_{}", owner.army_code(st.era));
                        pg.sprites
                            .push(sprite(&seal, sat, px(12.0, sw), rgb, 192.0 * a, false));
                    }
                }
            }
        }
        // Fleet icons (f29, f30): the outline in the team's colour, the icon
        // white over it; the carried fleet pulses and whitens.
        for f in &st.fleets {
            let slot = usize::from(f.owner == GcFaction::Side1);
            // `[ours]` the carried fleet stays on its planet (the console
            // drew it at the planned destination, f29; with a pointer that
            // read as a ship to click); the scrolling lane shows the plan.
            let at_planet = f.planet.as_str();
            let Some((at, w)) = project(matrix(at_planet).transform_point3(FLEET_SLOT[slot]))
            else {
                continue;
            };
            let code = f.owner.army_code(st.era);
            let mut rgb = self.team_rgb(st, Some(f.owner));
            if self.carrying == Some(f.id) {
                let k = 0.6 + 0.4 * (std::f32::consts::TAU * self.time).sin();
                let white = 255.0 * (1.0 - k);
                rgb = rgb.map(|c| (c * k + white).fmin(255.0));
            }
            let half = px(16.0, w);
            let stroke = format!("{code}_fleet_normal_stroke");
            let icon = format!("{code}_fleet_normal_icon");
            pg.sprites
                .push(sprite(&stroke, at, half, rgb, 255.0 * a, false));
            pg.sprites
                .push(sprite(&icon, at, half, WHITE, 255.0 * a, false));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuRow {
    Resume,
    Save,
    Load,
    Quit,
    /// `[ours]` A network guest picks another side ([`Popup::Seat`]).
    Side,
    /// `[ours]` The network host gives the sides waiting for away players
    /// to the AI ([`GcState::hand_to_ai`]).
    HandToAi,
}

/// The map's nodes: the campaign's planets and the waypoints on its lanes.
fn map_nodes(st: &GcState) -> Vec<&'static str> {
    st.active_planets()
        .iter()
        .map(|p| p.id)
        .chain(st.waypoints())
        .collect()
}

/// The menu face has no slash or dashes: "(1/7)" reads "(1 of 7)" and a
/// dash is a hyphen.
fn menu_face_text(s: &str) -> String {
    s.replace('/', " of ")
        .replace(['\u{2014}', '\u{2013}'], "-")
}

/// Each side's base (`ifs_freeform_init_cw` / `_gcw` `planetBase`): Kamino and
/// Geonosis in the Clone Wars, Hoth and Endor in the Civil War.
fn base_of(era: GcEra, f: GcFaction) -> &'static str {
    match (era, f) {
        (GcEra::CloneWars, GcFaction::Side0) => "kam",
        (GcEra::CloneWars, GcFaction::Side1) => "geo",
        (GcEra::GalacticCivilWar, GcFaction::Side0) => "hot",
        (GcEra::GalacticCivilWar, GcFaction::Side1) => "end",
    }
}

/// `owner`'s colour with `blue_side` blue ([`GcScreen::team_rgb`]).
fn side_rgb(blue_side: GcFaction, owner: Option<GcFaction>) -> [f32; 3] {
    let Some(owner) = owner else {
        return WHITE;
    };
    if owner == blue_side {
        BLUE
    } else {
        RED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_viewers_side_is_blue_and_the_other_red() {
        let s = GcScreen::from_active(GcState::new(0, vec![GcSeat::local(GcFaction::Side1)], 1));
        let st = s.state.as_ref().unwrap();
        assert_eq!(s.team_rgb(st, Some(GcFaction::Side1)), BLUE);
        assert_eq!(s.team_rgb(st, Some(GcFaction::Side0)), RED);
        assert_eq!(s.team_rgb(st, None), WHITE);
        let shared = GcState::new(
            0,
            vec![
                GcSeat::local(GcFaction::Side1),
                GcSeat::local(GcFaction::Side0),
            ],
            1,
        );
        let s = GcScreen::from_active(shared);
        let st = s.state.as_ref().unwrap();
        assert_eq!(
            s.team_rgb(st, Some(GcFaction::Side0)),
            BLUE,
            "a shared screen"
        );
    }

    #[test]
    fn a_base_starts_with_its_own_side_where_the_scenario_has_it() {
        for (i, sc) in SCENARIOS.iter().enumerate() {
            let st = GcState::new(i, vec![GcSeat::local(GcFaction::Side0)], 1);
            for f in [GcFaction::Side0, GcFaction::Side1] {
                let base = base_of(sc.era, f);
                if let Some(owner) = st.owners.get(base) {
                    assert_ne!(*owner, Some(f.opponent()), "{} {base}", sc.id);
                }
            }
        }
    }

    /// A network guest with no side is asked for one, its choice goes to
    /// the host, and once seated it moves only on its side's turn.
    #[test]
    fn a_guest_picks_a_side_and_moves_on_its_turn() {
        let mut st = GcState::new(0, vec![GcSeat::local(GcFaction::Side0)], 1);
        let mut slot = None;
        GcScreen::sync_mp_guest(&mut slot, st.clone(), 1, "guest");
        let s = slot.as_mut().unwrap();
        assert_eq!(s.popup, Some(Popup::Seat), "asked for a side");
        assert!(!s.local_can_act());
        s.focus = 1;
        let out = s.step_popup(Keys::from_edges(16));
        assert!(matches!(out, GcUiOutcome::MpSeat(Some(GcFaction::Side1))));
        GcScreen::sync_mp_guest(&mut slot, st.clone(), 1, "guest");
        assert_eq!(
            slot.as_ref().unwrap().popup,
            None,
            "not asked twice while waiting"
        );

        st.seat(1, "guest", Some(GcFaction::Side1));
        GcScreen::sync_mp_guest(&mut slot, st.clone(), 1, "guest");
        let s = slot.as_mut().unwrap();
        assert_eq!(s.player_side(s.state.as_ref().unwrap()), GcFaction::Side1);
        assert!(!s.local_can_act(), "the host's side moves first");
        st.apply_action(GcFaction::Side0, GcAction::EndTurn)
            .unwrap();
        GcScreen::sync_mp_guest(&mut slot, st, 1, "guest");
        let s = slot.as_mut().unwrap();
        assert!(s.local_can_act());
        let mut out = GcUiOutcome::None;
        assert!(s.dispatch(GcAction::EndTurn, &mut out));
        let seen_now = s.state.as_ref().unwrap().revision;
        assert!(
            matches!(
                out,
                GcUiOutcome::MpAction {
                    action: GcAction::EndTurn,
                    seen
                } if seen == seen_now
            ),
            "sent with the revision it was made on, not applied"
        );
    }

    /// `[ours]` A guest sharing its side with two partners ends the turn,
    /// waits for the partners it names, and may take its End Turn back.
    #[test]
    fn a_guest_ends_a_shared_turn_and_may_take_it_back() {
        let mut st = GcState::new(
            0,
            vec![GcSeat {
                slot: 0,
                name: "host".to_owned(),
                side: GcFaction::Side0,
            }],
            1,
        );
        st.seat(1, "guest", Some(GcFaction::Side0));
        st.seat(2, "Max", Some(GcFaction::Side0));
        let mut slot = None;
        GcScreen::sync_mp_guest(&mut slot, st.clone(), 1, "guest");
        let s = slot.as_mut().unwrap();
        assert!(s.local_can_act(), "partners all move on their side's turn");
        let mut out = GcUiOutcome::None;
        s.confirm_end_turn(&mut out);
        assert!(matches!(
            out,
            GcUiOutcome::MpAction {
                action: GcAction::EndTurn,
                ..
            }
        ));

        st.apply_for(1, st.revision, GcAction::EndTurn).unwrap();
        GcScreen::sync_mp_guest(&mut slot, st.clone(), 1, "guest");
        let s = slot.as_mut().unwrap();
        assert!(s.local_can_act() && s.local_has_ended());
        assert_eq!(
            s.partners_text(s.state.as_ref().unwrap()),
            "Waiting for host, Max to end the turn"
        );
        let mut out = GcUiOutcome::None;
        s.confirm_end_turn(&mut out);
        assert!(
            matches!(
                out,
                GcUiOutcome::MpAction {
                    action: GcAction::KeepPlaying,
                    ..
                }
            ),
            "its second Accept takes the End Turn back"
        );
    }

    /// The network host picks the scenario and its side, and the campaign
    /// starts with it alone seated: no Players page.
    #[test]
    fn a_network_host_starts_seated_alone() {
        let mut s = GcScreen::open_mp_host("host");
        s.focus = 0;
        s.step_popup(Keys::from_edges(16));
        assert_eq!(s.popup, Some(Popup::Side));
        s.focus = 1;
        s.step_popup(Keys::from_edges(16));
        let st = s.state.as_ref().expect("the campaign is up");
        assert_eq!(
            st.seats,
            [GcSeat {
                slot: 0,
                name: "host".to_owned(),
                side: GcFaction::Side1
            }]
        );
        assert_eq!(st.active_faction, GcFaction::Side1);
    }

    /// `side` attacks the nearest enemy planet or fleet in reach.
    fn attack(st: &mut GcState, side: GcFaction) {
        let order = st
            .fleets
            .iter()
            .filter(|f| f.owner == side)
            .find_map(|f| {
                st.valid_moves_for(f.id)
                    .into_iter()
                    .find(|p| {
                        st.planet_owner(p) == Some(side.opponent())
                            || st.fleet_at(p, side.opponent()).is_some()
                    })
                    .map(|to| GcAction::MoveFleet {
                        fleet_id: f.id,
                        to_planet: to,
                    })
            })
            .expect("an attack in reach");
        st.apply_action(side, order).unwrap();
    }

    fn accept() -> Keys {
        Keys::from_edges(16)
    }

    /// Against the AI: with no card Attack goes straight to the battle; with
    /// cards the list opens on the equipped one, and the battle starts once
    /// it is played (the AI chose at once).
    #[test]
    fn the_player_chooses_a_card_and_the_battle_starts() {
        let mut st = GcState::new(0, vec![GcSeat::local(GcFaction::Side0)], 3);
        attack(&mut st, GcFaction::Side0);
        let mut s = GcScreen::from_active(st);
        s.popup = Some(Popup::Battle);
        assert!(s.may_auto_resolve(), "against the AI");
        assert!(matches!(s.step_popup(accept()), GcUiOutcome::None));
        assert!(
            s.state.as_ref().unwrap().battle_ready(),
            "no card to choose"
        );
        assert!(matches!(
            s.step_popup(Keys::default()),
            GcUiOutcome::LaunchBattle(_)
        ));
        assert!(
            matches!(s.step_popup(Keys::default()), GcUiOutcome::None),
            "started once"
        );

        let mut st = GcState::new(0, vec![GcSeat::local(GcFaction::Side0)], 3);
        st.owned_bonuses[0] = vec![GcBonus::Leader, GcBonus::Garrison];
        st.equipped_bonus[0] = Some(GcBonus::Leader);
        attack(&mut st, GcFaction::Side0);
        let mut s = GcScreen::from_active(st);
        s.popup = Some(Popup::Battle);
        s.step_popup(accept());
        assert_eq!(s.popup, Some(Popup::Card(GcFaction::Side0)));
        assert_eq!(
            s.card_rows(GcFaction::Side0)[s.focus],
            Some(GcBonus::Leader)
        );
        s.step_popup(accept());
        assert_eq!(s.popup, Some(Popup::Battle));
        let b = s.state.as_ref().unwrap().pending_battle.clone().unwrap();
        assert_eq!(b.bonuses[0], Some(GcBonus::Leader));
        match s.step_popup(Keys::default()) {
            GcUiOutcome::LaunchBattle(battle) => {
                assert_eq!(battle.bonuses[0], Some(GcBonus::Leader), "the card goes in")
            }
            _ => panic!("the battle starts"),
        }
    }

    /// In Versus a guest chooses its own side's card and sends it; only the
    /// host's screen starts the battle, and nobody may settle it unplayed.
    #[test]
    fn a_guest_sends_its_card_and_the_host_starts_the_battle() {
        let seats = vec![
            GcSeat::local(GcFaction::Side0),
            GcSeat {
                slot: 1,
                name: "guest".into(),
                side: GcFaction::Side1,
            },
        ];
        let mut st = GcState::new(0, seats, 3);
        st.owned_bonuses[1] = vec![GcBonus::Garrison];
        attack(&mut st, GcFaction::Side0);
        let mut slot = None;
        GcScreen::sync_mp_guest(&mut slot, st.clone(), 1, "guest");
        let g = slot.as_mut().unwrap();
        g.popup = Some(Popup::Battle);
        assert!(!g.may_auto_resolve());
        g.step_popup(accept());
        assert_eq!(g.popup, Some(Popup::Card(GcFaction::Side1)));
        let out = g.step_popup(accept());
        assert!(matches!(
            out,
            GcUiOutcome::MpAction {
                action: GcAction::PlayCard {
                    side: GcFaction::Side1,
                    card: Some(GcBonus::Garrison)
                },
                ..
            }
        ));

        st.apply_for(
            1,
            0,
            GcAction::PlayCard {
                side: GcFaction::Side1,
                card: Some(GcBonus::Garrison),
            },
        )
        .unwrap();
        let mut host = GcScreen::from_active(st.clone());
        host.mp_session = true;
        host.popup = Some(Popup::Battle);
        assert!(
            !host.may_auto_resolve(),
            "a battle between players is fought"
        );
        assert!(
            matches!(host.step_popup(Keys::default()), GcUiOutcome::None),
            "the host's own card"
        );
        host.step_popup(accept());
        assert!(matches!(
            host.step_popup(Keys::default()),
            GcUiOutcome::LaunchBattle(_)
        ));

        let mut slot = None;
        GcScreen::sync_mp_guest(&mut slot, host.state.clone().unwrap(), 1, "guest");
        let g = slot.as_mut().unwrap();
        g.popup = Some(Popup::Battle);
        assert!(
            matches!(g.step_popup(Keys::default()), GcUiOutcome::None),
            "a guest never starts it"
        );
    }

    /// A side waiting for an away player: the side picker names them, the
    /// map says who it waits for, and the host's menu hands the side to the
    /// AI, which then moves.
    #[test]
    fn the_host_hands_a_waiting_side_to_the_ai() {
        let mut st = GcState::new(
            0,
            vec![
                GcSeat::local(GcFaction::Side0),
                GcSeat {
                    slot: 1,
                    name: "Bo".into(),
                    side: GcFaction::Side1,
                },
            ],
            3,
        );
        st.apply_action(GcFaction::Side0, GcAction::EndTurn)
            .unwrap();
        st.step_away(1);
        let mut s = GcScreen::from_active(st);
        s.mp_session = true;
        s.popup = Some(Popup::Seat);
        assert!(
            s.rows()[1].label.contains("Bo away"),
            "{:?}",
            s.rows()[1].label
        );
        let st = s.state.as_ref().unwrap();
        assert_eq!(
            s.waiting_text(st, GcFaction::Side1),
            "Waiting for Bo to return"
        );

        s.popup = Some(Popup::Menu);
        let k = s
            .menu_rows()
            .iter()
            .position(|r| *r == MenuRow::HandToAi)
            .expect("offered while a side waits");
        s.focus = k;
        s.step_popup(accept());
        let st = s.state.as_ref().unwrap();
        assert!(st.away.is_empty());
        assert!(
            st.active_faction == GcFaction::Side0 || st.pending_battle.is_some(),
            "the AI took the CIS turn"
        );
        assert!(!s.menu_rows().contains(&MenuRow::HandToAi));
    }

    #[test]
    fn enter_is_accept_not_start() {
        let k = Keys::from_edges(16 | 64);
        assert!(k.accept && !k.start);
        assert!(Keys::from_edges(64).start);
    }

    #[test]
    fn the_cursor_starts_on_a_fleet_of_the_player() {
        let s = GcScreen::from_active(GcState::new(0, vec![GcSeat::local(GcFaction::Side0)], 1));
        let st = s.state.as_ref().unwrap();
        let c = s.cursor.as_deref().unwrap();
        assert!(st.fleet_at(c, GcFaction::Side0).is_some());
        assert!(s.popup.is_none());
    }

    #[test]
    fn the_picker_opens_first_and_back_leaves() {
        let mut s = GcScreen::open_solo();
        assert_eq!(s.popup, Some(Popup::Picker));
        let back = GcInput {
            edges: 32,
            ..GcInput::default()
        };
        assert!(matches!(
            s.step(&back, &[], 0.016),
            GcUiOutcome::CloseToShell
        ));
    }
}
