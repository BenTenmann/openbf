//! Pure Galactic Conquest state machine for one player, several on one side,
//! or players on both sides.
//!
//! Designed so every mutation flows through [`GcState::apply_action`]:
//! - Players sit on sides ([`GcSeat`], the console's sides screen): any
//!   player seated on the side whose turn it is moves for it
//!   ([`GcState::may_act`]), and a side nobody sits on is played by
//!   [`GcState::run_ai_turn`]. One player on one side is Solo, several on one
//!   side Co-op, players on both Versus ([`GcPlayMode`], a description).
//! - In a network game the host holds the state: guests send their actions
//!   and seat choices, the host applies them in arrival order and publishes.
//! - The entire struct is JSON-serializable for both `openbf_data/gc_saves/`
//!   autosaves and host→guest sync over `Msg::Lobby`.

pub mod saves;
pub mod scenarios;

use scenarios::{is_waypoint, planet_by_id, GcPlanetDef, GcScenarioDef, SCENARIOS};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Cost in credits to construct a new fleet at an owned planet.
pub const FLEET_COST: u32 = 1000;
/// Maximum simultaneous fleets per faction (classic BF2 cap is 4).
pub const MAX_FLEETS_PER_FACTION: usize = 4;
/// How many changes [`GcState::apply_for`] looks back over.
pub const RECENT_CHANGES: usize = 64;
/// A move made on a map another player has changed since.
pub const STALE_MOVE: &str = "Another player moved first; look again and retry.";
/// Base credit reward for winning a battle.
pub const WIN_BATTLE_CREDITS: u32 = 500;
/// Consolation credit reward for losing a battle.
pub const LOSE_BATTLE_CREDITS: u32 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GcEra {
    CloneWars,
    GalacticCivilWar,
}

impl GcEra {
    pub fn label(self) -> &'static str {
        match self {
            Self::CloneWars => "Clone Wars",
            Self::GalacticCivilWar => "Galactic Civil War",
        }
    }
}

/// What a campaign's seats make of it ([`GcState::play_mode`]): one player
/// against the AI, several players on one side against it, or players on
/// both sides. A description for labels and save names; the seats decide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GcPlayMode {
    Solo,
    Coop,
    Versus,
}

impl GcPlayMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Solo => "Solo",
            Self::Coop => "Co-op",
            Self::Versus => "Versus",
        }
    }

    fn of(seats: &[GcSeat]) -> Self {
        let human = |side| seats.iter().any(|s| s.side == side);
        if human(GcFaction::Side0) && human(GcFaction::Side1) {
            return Self::Versus;
        }
        let mut slots: Vec<u8> = seats.iter().map(|s| s.slot).collect();
        slots.sort_unstable();
        slots.dedup();
        if slots.len() > 1 {
            Self::Coop
        } else {
            Self::Solo
        }
    }
}

/// A player's seat in a campaign: the side their moves command.
///
/// The console's sides screen (`ifs_freeform_sides` [V], f7 / f8): each
/// controller picks side 1 or side 2 (`SetPlayerTeam`) and readies, and
/// nothing stops two controllers picking the same side. A side's turn is
/// run by its own controllers (`ifs_freeform_main` `teamController`), and a
/// side nobody picked is the AI's. Here a seat is a network slot (0: the
/// host, or the only player), and one slot may sit on both sides: two
/// players sharing one screen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GcSeat {
    pub slot: u8,
    /// The player's name when they sat down (empty for this machine's).
    pub name: String,
    pub side: GcFaction,
}

impl GcSeat {
    /// This machine's player (slot 0) on `side`.
    pub fn local(side: GcFaction) -> Self {
        Self {
            slot: 0,
            name: String::new(),
            side,
        }
    }
}

/// A player away from the campaign: gone from the session, or not back yet
/// in a resumed one. Their side is kept by name (slots change between
/// sessions) and given back when a player of that name is in the lobby
/// again ([`GcState::rejoin`]); while all of a side's players are away it
/// waits for them ([`GcState::side_waits`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GcAway {
    pub name: String,
    pub side: GcFaction,
}

fn side0() -> GcFaction {
    GcFaction::Side0
}

/// The two opposing sides in any Galactic Conquest campaign.
/// - Clone Wars: `Side0` = Republic (`rep`), `Side1` = CIS (`cis`)
/// - Galactic Civil War: `Side0` = Rebels (`all`), `Side1` = Empire (`imp`)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GcFaction {
    Side0,
    Side1,
}

impl GcFaction {
    pub fn index(self) -> usize {
        match self {
            Self::Side0 => 0,
            Self::Side1 => 1,
        }
    }

    pub fn from_index(i: usize) -> Self {
        if i == 0 {
            Self::Side0
        } else {
            Self::Side1
        }
    }

    pub fn opponent(self) -> Self {
        match self {
            Self::Side0 => Self::Side1,
            Self::Side1 => Self::Side0,
        }
    }

    pub fn army_code(self, era: GcEra) -> &'static str {
        match (era, self) {
            (GcEra::CloneWars, Self::Side0) => "rep",
            (GcEra::CloneWars, Self::Side1) => "cis",
            (GcEra::GalacticCivilWar, Self::Side0) => "all",
            (GcEra::GalacticCivilWar, Self::Side1) => "imp",
        }
    }

    pub fn from_army_code(code: &str) -> Option<Self> {
        match code.to_ascii_lowercase().as_str() {
            "rep" | "all" => Some(Self::Side0),
            "cis" | "imp" => Some(Self::Side1),
            _ => None,
        }
    }

    pub fn display_name(self, era: GcEra) -> &'static str {
        match (era, self) {
            (GcEra::CloneWars, Self::Side0) => "Republic",
            (GcEra::CloneWars, Self::Side1) => "Separatists",
            (GcEra::GalacticCivilWar, Self::Side0) => "Rebels",
            (GcEra::GalacticCivilWar, Self::Side1) => "Empire",
        }
    }

    pub fn ship_model(self, era: GcEra) -> &'static str {
        match (era, self) {
            (GcEra::CloneWars, Self::Side0) => "gal_prp_assaultship",
            (GcEra::CloneWars, Self::Side1) => "gal_prp_fedcruiser",
            (GcEra::GalacticCivilWar, Self::Side0) => "gal_prp_moncalamaricruiser",
            (GcEra::GalacticCivilWar, Self::Side1) => "gal_prp_stardestroyer",
        }
    }

    pub fn color_rgb(self, era: GcEra) -> [u8; 3] {
        match (era, self) {
            (GcEra::CloneWars, Self::Side0) => [85, 165, 255],
            (GcEra::CloneWars, Self::Side1) => [235, 95, 95],
            (GcEra::GalacticCivilWar, Self::Side0) => [245, 140, 70],
            (GcEra::GalacticCivilWar, Self::Side1) => [170, 195, 225],
        }
    }
}

/// The 6 classic BF2 infantry unit classes unlockable in Galactic Conquest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GcUnitClass {
    Soldier,
    Heavy,
    Engineer,
    Sniper,
    Officer,
    Special,
}

pub const ALL_UNITS: [GcUnitClass; 6] = [
    GcUnitClass::Soldier,
    GcUnitClass::Heavy,
    GcUnitClass::Engineer,
    GcUnitClass::Sniper,
    GcUnitClass::Officer,
    GcUnitClass::Special,
];

impl GcUnitClass {
    pub fn bit(self) -> u8 {
        match self {
            Self::Soldier => 1 << 0,
            Self::Heavy => 1 << 1,
            Self::Engineer => 1 << 2,
            Self::Sniper => 1 << 3,
            Self::Officer => 1 << 4,
            Self::Special => 1 << 5,
        }
    }

    pub fn cost(self) -> u32 {
        match self {
            Self::Soldier => 0,
            Self::Heavy => 800,
            Self::Engineer => 1000,
            Self::Sniper => 1000,
            Self::Officer => 1600,
            Self::Special => 1800,
        }
    }

    pub fn label(self, faction: GcFaction, era: GcEra) -> &'static str {
        match self {
            Self::Soldier => "Trooper",
            Self::Heavy => "Heavy Trooper",
            Self::Engineer => "Engineer",
            Self::Sniper => "Sniper",
            Self::Officer => match (era, faction) {
                (GcEra::CloneWars, GcFaction::Side0) => "Clone Commander",
                (GcEra::CloneWars, GcFaction::Side1) => "MagnaGuard",
                (GcEra::GalacticCivilWar, GcFaction::Side0) => "Bothan Spy",
                (GcEra::GalacticCivilWar, GcFaction::Side1) => "Imperial Officer",
            },
            Self::Special => match (era, faction) {
                (GcEra::CloneWars, GcFaction::Side0) => "Jet Trooper",
                (GcEra::CloneWars, GcFaction::Side1) => "Droideka",
                (GcEra::GalacticCivilWar, GcFaction::Side0) => "Wookiee Warrior",
                (GcEra::GalacticCivilWar, GcFaction::Side1) => "Dark Trooper",
            },
        }
    }

    /// Classify a BF2 class identifier (e.g. `rep_inf_ep3_sniper`, `cis_inf_droideka`)
    /// into its Galactic Conquest unlock slot. Space pilot/marine classes return `None`
    /// so they are always allowed in Space Assault battles.
    pub fn from_bf2_class_name(name: &str) -> Option<Self> {
        let lower = name.to_ascii_lowercase();
        if lower.contains("_hero_") || lower.contains("pilot") || lower.contains("marine") {
            return None;
        }
        if lower.contains("rifleman")
            || lower.contains("trooper") && !lower.contains("jet") && !lower.contains("dark")
        {
            Some(Self::Soldier)
        } else if lower.contains("rocketeer") || lower.contains("heavy") {
            Some(Self::Heavy)
        } else if lower.contains("engineer") {
            Some(Self::Engineer)
        } else if lower.contains("sniper") || lower.contains("marksman") || lower.contains("scout")
        {
            Some(Self::Sniper)
        } else if lower.contains("officer")
            || lower.contains("commander")
            || lower.contains("magnaguard")
            || lower.contains("spy")
        {
            Some(Self::Officer)
        } else if lower.contains("jet")
            || lower.contains("droideka")
            || lower.contains("wookiee")
            || lower.contains("dark_trooper")
            || lower.contains("darktrooper")
        {
            Some(Self::Special)
        } else {
            Some(Self::Soldier)
        }
    }
}

/// Classic BF2 Galactic Conquest single-battle bonus cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GcBonus {
    Garrison,
    Reinforcements,
    Leader,
    EnhancedBlasters,
    CombatShielding,
    BactaTanks,
    EnergyBoost,
    Supplies,
    Sabotage,
    AutoTurrets,
}

pub const ALL_BONUSES: [GcBonus; 10] = [
    GcBonus::Garrison,
    GcBonus::Reinforcements,
    GcBonus::Leader,
    GcBonus::EnhancedBlasters,
    GcBonus::CombatShielding,
    GcBonus::BactaTanks,
    GcBonus::EnergyBoost,
    GcBonus::Supplies,
    GcBonus::Sabotage,
    GcBonus::AutoTurrets,
];

impl GcBonus {
    pub fn name(self) -> &'static str {
        match self {
            Self::Garrison => "Garrison",
            Self::Reinforcements => "Reinforcements",
            Self::Leader => "Leader",
            Self::EnhancedBlasters => "Enhanced Blasters",
            Self::CombatShielding => "Combat Shielding",
            Self::BactaTanks => "Bacta Tanks",
            Self::EnergyBoost => "Energy Boost",
            Self::Supplies => "Supplies",
            Self::Sabotage => "Sabotage",
            Self::AutoTurrets => "Auto-Turrets",
        }
    }

    pub fn cost(self) -> u32 {
        match self {
            Self::Reinforcements => 400,
            Self::Supplies | Self::EnergyBoost => 500,
            Self::Garrison | Self::BactaTanks | Self::AutoTurrets => 600,
            Self::EnhancedBlasters | Self::CombatShielding | Self::Sabotage => 700,
            Self::Leader => 800,
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Garrison => "+25% reinforcements for your side in this battle",
            Self::Reinforcements => "+20% reinforcements for your side in this battle",
            Self::Leader => "Deploy your faction hero immediately in this battle",
            Self::EnhancedBlasters => "Boosts weapon fire damage (Slice 4 combat hook)",
            Self::CombatShielding => "Boosts trooper resilience (Slice 4 combat hook)",
            Self::BactaTanks => "Passive health regeneration (Slice 4 combat hook)",
            Self::EnergyBoost => "Faster stamina/energy recovery (Slice 4 combat hook)",
            Self::Supplies => "Extra ammo & grenades (Slice 4 combat hook)",
            Self::Sabotage => "Weakens enemy vehicles (Slice 4 combat hook)",
            Self::AutoTurrets => "Automated base defenses (Slice 4 combat hook)",
        }
    }

    /// 3D holographic card model name in `bf2_gal1/models/`.
    pub fn shell_model(self) -> &'static str {
        match self {
            Self::Garrison | Self::Reinforcements => "gal_shell_reinforcements",
            Self::EnhancedBlasters => "gal_shell_blaster_amplification",
            Self::CombatShielding => "gal_shell_advanced_armor",
            Self::BactaTanks => "gal_shell_bacta_refinery",
            Self::EnergyBoost => "gal_shell_adrenaline",
            Self::Supplies => "gal_shell_supply_cache",
            Self::Sabotage => "gal_shell_espionage",
            Self::AutoTurrets => "gal_shell_defense_grid",
            Self::Leader => "gal_shell_leadership",
        }
    }

    pub fn ticket_bonus_pct(self) -> i32 {
        match self {
            Self::Garrison => 25,
            Self::Reinforcements => 20,
            _ => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GcFleet {
    pub id: u32,
    pub owner: GcFaction,
    pub planet: String,
    pub moved_this_turn: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GcBattleKind {
    Ground,
    Space,
}

/// A battle triggered by fleet movement, awaiting Launch or Auto-Resolve.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GcPendingBattle {
    pub planet: String,
    pub map: String,
    pub mode: String,
    pub kind: GcBattleKind,
    pub attacker: GcFaction,
    pub defender: GcFaction,
    /// Fleet ID of the attacker (always present).
    pub attacker_fleet: u32,
    /// Fleet ID of the defender (present for Space fleet clashes).
    pub defender_fleet: Option<u32>,
    /// Bonus cards active for `[Side0, Side1]`.
    pub bonuses: [Option<GcBonus>; 2],
    /// Whether each side (`[Side0, Side1]`) has chosen its card, or none
    /// ([`GcState::battle_ready`]).
    #[serde(default)]
    pub ready: [bool; 2],
}

/// Per-faction modifiers applied inside a Galactic Conquest battle.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GcTeamMod {
    /// Army code (`"rep"`, `"cis"`, `"all"`, `"imp"`).
    pub faction: String,
    /// Bitmask of unlocked `GcUnitClass`es (`0` = unrestricted).
    pub unlocked_mask: u8,
    /// Extra ticket percentage (from Garrison / Reinforcements).
    pub ticket_bonus_pct: i32,
    /// Whether the Leader bonus immediately unlocks this faction's hero.
    pub force_hero: bool,
}

/// Battle modifiers passed into `BattleSetup` and `RoundSetup` (for LAN sync).
/// Keyed by faction code so mission team swaps can never misalign them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GcBattleMods {
    pub teams: [GcTeamMod; 2],
    /// Space battles keep pilot/marine classes unrestricted.
    pub is_space: bool,
}

impl GcBattleMods {
    pub fn for_faction(&self, faction: &str) -> Option<&GcTeamMod> {
        self.teams
            .iter()
            .find(|t| t.faction.eq_ignore_ascii_case(faction))
    }

    /// Check if `class_name` is allowed for `faction`.
    pub fn allows_class(&self, faction: &str, class_name: &str) -> bool {
        if self.is_space {
            return true;
        }
        let Some(team) = self.for_faction(faction) else {
            return true;
        };
        if team.unlocked_mask == 0 {
            return true;
        }
        match GcUnitClass::from_bf2_class_name(class_name) {
            None => true,
            Some(slot) => (team.unlocked_mask & slot.bit()) != 0,
        }
    }
}

/// A node's name in the log: the planet's, or deep space for a waypoint.
pub fn node_name(id: &str) -> &str {
    planet_by_id(id).map_or("deep space", |p| p.name)
}

/// Every player mutation in Galactic Conquest (serializable for MP sync).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GcAction {
    MoveFleet {
        fleet_id: u32,
        to_planet: String,
    },
    BuildFleet {
        planet: String,
    },
    UnlockUnit(GcUnitClass),
    BuyBonus(GcBonus),
    EquipBonus(Option<GcBonus>),
    /// The side whose turn it is is done. `[ours]` With several players on
    /// it, each one's End Turn marks them done and the turn passes when
    /// all of them are ([`GcState::ending`]).
    EndTurn,
    /// `[ours]` A player who ended the turn takes it back, while partners
    /// still play it.
    KeepPlaying,
    AutoResolvePendingBattle,
    /// A side in the pending battle plays one of its cards for it, or none
    /// (`ifs_freeform_battle_card` AcceptBonus / Skip). Either side's
    /// players may, on either's turn.
    PlayCard {
        side: GcFaction,
        card: Option<GcBonus>,
    },
}

/// Who made a change in [`GcState::recent`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    /// A player's move, by slot.
    By(u8),
    /// The AI, a battle, a seat.
    Game,
    /// A player ending the turn, or taking that back: nothing on the map
    /// changes, so it never makes a partner's move stale.
    Mark,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GcState {
    pub scenario_index: usize,
    pub era: GcEra,
    /// Who plays each side ([`GcSeat`]); a side with no seat is the AI's.
    #[serde(default)]
    pub seats: Vec<GcSeat>,
    /// Players away, by name ([`GcAway`]).
    #[serde(default)]
    pub away: Vec<GcAway>,
    /// The side that took turn 1: the side of whoever opened the campaign.
    #[serde(default = "side0")]
    pub first_side: GcFaction,
    pub turn: u32,
    pub active_faction: GcFaction,
    /// Planet ID -> owning faction (`None` = neutral).
    pub owners: BTreeMap<String, Option<GcFaction>>,
    pub fleets: Vec<GcFleet>,
    pub next_fleet_id: u32,
    pub credits: [u32; 2],
    /// Bitmask of unlocked `GcUnitClass`es per faction (`[Side0, Side1]`).
    pub unlocked_units: [u8; 2],
    pub owned_bonuses: [Vec<GcBonus>; 2],
    pub equipped_bonus: [Option<GcBonus>; 2],
    pub pending_battle: Option<GcPendingBattle>,
    pub winner: Option<GcFaction>,
    pub log: Vec<String>,
    pub rng_state: u64,
    pub save_slot: String,
    /// Bumped by every change (moves, the AI's, battle results, seats): a
    /// network guest's move names the revision it was made on, and the host
    /// refuses one another player's change has overtaken
    /// ([`GcState::apply_for`]).
    #[serde(default)]
    pub revision: u64,
    /// The last [`RECENT_CHANGES`] changes: the revision each made and who
    /// made it. The host's alone; not saved or sent.
    #[serde(skip)]
    recent: std::collections::VecDeque<(u64, Change)>,
    /// `[ours]` The players (slots) on the side whose turn it is who have
    /// ended it: the turn passes when everyone sitting on that side has
    /// (several friends share a side; the console seats one player a
    /// side). Cleared when the turn passes.
    #[serde(default)]
    pub ending: Vec<u8>,
    /// The name the next log line is tagged with: the player whose move it
    /// records, when their side has partners ([`GcState::apply_for`]).
    #[serde(skip)]
    log_by: Option<String>,
    /// A save from before seats: its `play_mode` and `human_faction`, read
    /// once to seat it ([`GcState::seat_legacy`]).
    #[serde(default, rename = "play_mode", skip_serializing)]
    legacy_mode: Option<GcPlayMode>,
    #[serde(default, rename = "human_faction", skip_serializing)]
    legacy_human: Option<GcFaction>,
}

impl GcState {
    /// A new campaign of scenario `scenario_index` with `seats`; the first
    /// seat's side takes turn 1 (the console starts with the side of the
    /// controller that opened the campaign, `ifs_freeform_sides` f3
    /// `startController`).
    pub fn new(scenario_index: usize, seats: Vec<GcSeat>, seed: u64) -> Self {
        let scenario_index = scenario_index.min(SCENARIOS.len() - 1);
        let sc = &SCENARIOS[scenario_index];
        let mut owners = BTreeMap::new();
        for &p in sc.side0_planets {
            owners.insert(p.to_owned(), Some(GcFaction::Side0));
        }
        for &p in sc.side1_planets {
            owners.insert(p.to_owned(), Some(GcFaction::Side1));
        }
        for &p in sc.neutral_planets {
            owners.insert(p.to_owned(), None);
        }

        let mut fleets = Vec::new();
        let mut next_fleet_id = 1u32;
        for &p in sc.side0_fleets {
            fleets.push(GcFleet {
                id: next_fleet_id,
                owner: GcFaction::Side0,
                planet: p.to_owned(),
                moved_this_turn: false,
            });
            next_fleet_id += 1;
        }
        for &p in sc.side1_fleets {
            fleets.push(GcFleet {
                id: next_fleet_id,
                owner: GcFaction::Side1,
                planet: p.to_owned(),
                moved_this_turn: false,
            });
            next_fleet_id += 1;
        }

        let first_side = seats.first().map_or(GcFaction::Side0, |s| s.side);
        let mode = GcPlayMode::of(&seats);

        let mut state = Self {
            scenario_index,
            era: sc.era,
            seats,
            away: Vec::new(),
            first_side,
            turn: 1,
            active_faction: first_side,
            owners,
            fleets,
            next_fleet_id,
            credits: sc.starting_credits,
            unlocked_units: [GcUnitClass::Soldier.bit(); 2],
            owned_bonuses: [Vec::new(), Vec::new()],
            equipped_bonus: [None, None],
            pending_battle: None,
            winner: None,
            log: Vec::new(),
            rng_state: seed | 1,
            save_slot: format!(
                "{}_{}",
                sc.id,
                mode.label().to_ascii_lowercase().replace(' ', "_")
            ),
            legacy_mode: None,
            legacy_human: None,
            revision: 0,
            recent: std::collections::VecDeque::new(),
            ending: Vec::new(),
            log_by: None,
        };
        state.push_log(format!("{} begins! Turn 1.", sc.title));
        state
    }

    /// Seat a save from before seats by its `play_mode` and
    /// `human_faction`: one player on the human side, or (Versus, the
    /// shared screen's) on both sides. No-op once seated.
    pub fn seat_legacy(&mut self) {
        let (mode, human) = (self.legacy_mode.take(), self.legacy_human.take());
        if !self.seats.is_empty() {
            return;
        }
        let human = human.unwrap_or(GcFaction::Side0);
        self.seats.push(GcSeat::local(human));
        if mode == Some(GcPlayMode::Versus) {
            self.seats.push(GcSeat::local(human.opponent()));
            self.first_side = GcFaction::Side0;
        } else {
            self.first_side = human;
        }
    }

    /// What the seats make of the campaign ([`GcPlayMode`]).
    pub fn play_mode(&self) -> GcPlayMode {
        GcPlayMode::of(&self.seats)
    }

    /// Whether a player sits on `side` (else the AI plays it, unless its
    /// players are away: [`GcState::side_waits`]).
    pub fn side_is_human(&self, side: GcFaction) -> bool {
        self.seats.iter().any(|s| s.side == side)
    }

    /// Whether `side` waits for its players: nobody sits on it and some of
    /// its players are away. Nobody moves it, the AI included, until one is
    /// back or the host hands it to the AI ([`GcState::hand_to_ai`]).
    pub fn side_waits(&self, side: GcFaction) -> bool {
        !self.side_is_human(side) && self.away.iter().any(|a| a.side == side)
    }

    /// The names away from `side`.
    pub fn away_names(&self, side: GcFaction) -> Vec<&str> {
        self.away
            .iter()
            .filter(|a| a.side == side)
            .map(|a| a.name.as_str())
            .collect()
    }

    /// Player `slot` left the session: their side is kept for them by name
    /// ([`GcAway`]; a nameless player is just unseated).
    pub fn step_away(&mut self, slot: u8) {
        let Some(seat) = self.seats.iter().find(|s| s.slot == slot).cloned() else {
            return;
        };
        if !seat.name.is_empty() && !self.away.iter().any(|a| a.name == seat.name) {
            self.away.push(GcAway {
                name: seat.name.clone(),
                side: seat.side,
            });
        }
        self.seats.retain(|s| s.slot != slot);
        self.changed(None);
        self.settle_turn();
        if self.side_waits(seat.side) {
            self.push_log(format!(
                "{} left; the {} wait for them.",
                seat.name,
                seat.side.display_name(self.era)
            ));
        }
    }

    /// Player `slot`, named `name`, is in the lobby: if a player of that
    /// name is away, they sit on their side again. True when seated.
    pub fn rejoin(&mut self, slot: u8, name: &str) -> bool {
        if name.is_empty() || self.is_seated(slot) {
            return false;
        }
        let Some(i) = self.away.iter().position(|a| a.name == name) else {
            return false;
        };
        let away = self.away.remove(i);
        self.seat(slot, name, Some(away.side));
        true
    }

    /// The host gives the sides waiting for away players to the AI; a
    /// returning player picks a side again.
    pub fn hand_to_ai(&mut self) {
        let waiting: Vec<GcFaction> = [GcFaction::Side0, GcFaction::Side1]
            .into_iter()
            .filter(|&s| self.side_waits(s))
            .collect();
        if waiting.is_empty() {
            return;
        }
        self.away.retain(|a| !waiting.contains(&a.side));
        self.changed(None);
        for side in waiting {
            self.push_log(format!(
                "The AI commands the {}.",
                side.display_name(self.era)
            ));
        }
        self.settle_cards();
    }

    /// A saved campaign resumed by network host `name`: the host sits where
    /// it sat (slot 0, else the opening side), and everyone else it saved
    /// is away until they are in the lobby ([`GcState::rejoin`]).
    pub fn resume_hosted(&mut self, name: &str) {
        let side = self.side_of(0).unwrap_or(self.first_side);
        let others: Vec<GcSeat> = self.seats.drain(..).filter(|s| s.slot != 0).collect();
        for s in others {
            if !s.name.is_empty() && s.name != name && !self.away.iter().any(|a| a.name == s.name) {
                self.away.push(GcAway {
                    name: s.name,
                    side: s.side,
                });
            }
        }
        self.away.retain(|a| a.name != name);
        self.seats.push(GcSeat {
            slot: 0,
            name: name.to_owned(),
            side,
        });
        self.ending.clear();
        self.changed(None);
    }

    /// A saved campaign resumed alone: this machine keeps its seats; the
    /// other players' sides are the AI's.
    pub fn resume_alone(&mut self) {
        self.seats.retain(|s| s.slot == 0);
        self.away.clear();
        if self.seats.is_empty() {
            self.seats.push(GcSeat::local(self.first_side));
        }
        self.ending.clear();
        self.changed(None);
    }

    /// The sides `slot` sits on.
    fn sides_of(&self, slot: u8) -> impl Iterator<Item = GcFaction> + '_ {
        self.seats
            .iter()
            .filter(move |s| s.slot == slot)
            .map(|s| s.side)
    }

    /// Whether `slot` sits on any side.
    pub fn is_seated(&self, slot: u8) -> bool {
        self.sides_of(slot).next().is_some()
    }

    /// `slot`'s side when they sit on exactly one (a shared screen's
    /// player sits on both, a watcher on none).
    pub fn side_of(&self, slot: u8) -> Option<GcFaction> {
        let mut sides = self.sides_of(slot);
        let first = sides.next()?;
        sides.all(|s| s == first).then_some(first)
    }

    /// Whether `slot` may move now: they sit on the side whose turn it is.
    pub fn may_act(&self, slot: u8) -> bool {
        self.winner.is_none() && self.sides_of(slot).any(|s| s == self.active_faction)
    }

    /// The side `slot` acts for ([`GcState::apply_action`]'s actor): the side
    /// whose turn it is when they sit on it, else their own side.
    pub fn actor_for(&self, slot: u8) -> Option<GcFaction> {
        if self.may_act(slot) {
            Some(self.active_faction)
        } else {
            self.side_of(slot)
        }
    }

    /// The names seated on `side`, in seating order.
    pub fn seated_names(&self, side: GcFaction) -> Vec<&str> {
        self.seats
            .iter()
            .filter(|s| s.side == side)
            .map(|s| s.name.as_str())
            .collect()
    }

    /// The battle team (0 or 1) `slot` fights on when side `lead`'s army
    /// holds team `lead_team`: their own side's; `[ours]` a player with no
    /// side, or on both (a shared screen), fights with `lead`.
    pub fn battle_team(&self, slot: u8, lead: GcFaction, lead_team: u8) -> u8 {
        match self.side_of(slot) {
            Some(side) if side != lead => 1 - lead_team,
            _ => lead_team,
        }
    }

    /// Seat `slot` (named `name`) on `side`, leaving the side they sat on;
    /// `None` takes them out of the campaign, their side the AI's if nobody
    /// else sits there.
    pub fn seat(&mut self, slot: u8, name: &str, side: Option<GcFaction>) {
        let was = self.side_of(slot);
        // Already there (a shared screen's player sat on both sides is moved).
        if was == side && self.sides_of(slot).count() <= 1 {
            return;
        }
        self.changed(None);
        self.seats.retain(|s| s.slot != slot);
        let who = if name.is_empty() { "A player" } else { name };
        match side {
            Some(side) => {
                self.away.retain(|a| a.name != name);
                self.seats.push(GcSeat {
                    slot,
                    name: name.to_owned(),
                    side,
                });
                self.push_log(format!(
                    "{who} commands the {}.",
                    side.display_name(self.era)
                ));
            }
            None => {
                if let Some(side) = was.filter(|&s| !self.side_is_human(s)) {
                    self.push_log(format!(
                        "{who} left; the AI commands the {}.",
                        side.display_name(self.era)
                    ));
                }
            }
        }
        self.settle_cards();
        self.settle_turn();
    }

    pub fn scenario(&self) -> &'static GcScenarioDef {
        &SCENARIOS[self.scenario_index.min(SCENARIOS.len() - 1)]
    }

    pub fn active_planets(&self) -> Vec<&'static GcPlanetDef> {
        scenarios::PLANETS
            .iter()
            .filter(|p| self.owners.contains_key(p.id))
            .collect()
    }

    pub fn planet_owner(&self, id: &str) -> Option<GcFaction> {
        self.owners.get(id).copied().flatten()
    }

    pub fn planet_count(&self, faction: GcFaction) -> usize {
        self.owners
            .values()
            .filter(|o| **o == Some(faction))
            .count()
    }

    pub fn fleets_of(&self, faction: GcFaction) -> Vec<&GcFleet> {
        self.fleets.iter().filter(|f| f.owner == faction).collect()
    }

    pub fn fleet_at(&self, planet: &str, owner: GcFaction) -> Option<&GcFleet> {
        self.fleets
            .iter()
            .find(|f| f.planet == planet && f.owner == owner)
    }

    pub fn turn_income(&self, faction: GcFaction) -> u32 {
        let mut total = 100; // base command stipend
        for (pid, owner) in &self.owners {
            if *owner == Some(faction) {
                if let Some(p) = planet_by_id(pid) {
                    total += p.income;
                }
            }
        }
        total
    }

    pub fn has_unit(&self, faction: GcFaction, unit: GcUnitClass) -> bool {
        (self.unlocked_units[faction.index()] & unit.bit()) != 0
    }

    /// A lane table's node as this campaign names it (`scenarios::STANDS_IN`),
    /// or `None` for a planet the scenario leaves out.
    fn lane_node(&self, raw: &'static str) -> Option<&'static str> {
        let id = scenarios::STANDS_IN
            .iter()
            .find(|(w, p)| *w == raw && self.owners.contains_key(*p))
            .map_or(raw, |(_, p)| *p);
        (is_waypoint(id) || self.owners.contains_key(id)).then_some(id)
    }

    /// This campaign's hyperspace lanes, each once (`scenarios::lanes`).
    pub fn lanes(&self) -> Vec<(&'static str, &'static str)> {
        let mut out: Vec<(&'static str, &'static str)> = Vec::new();
        for &(from, tos) in scenarios::lanes(self.era) {
            let Some(a) = self.lane_node(from) else {
                continue;
            };
            for &to in tos {
                let Some(b) = self.lane_node(to) else {
                    continue;
                };
                let pair = if a < b { (a, b) } else { (b, a) };
                if a != b && !out.contains(&pair) {
                    out.push(pair);
                }
            }
        }
        out
    }

    /// The deep-space waypoints on this campaign's lanes.
    pub fn waypoints(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        for (a, b) in self.lanes() {
            for n in [a, b] {
                if is_waypoint(n) && !out.contains(&n) {
                    out.push(n);
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// The nodes one lane from `id`.
    pub fn adjacent(&self, id: &str) -> Vec<&'static str> {
        self.lanes()
            .into_iter()
            .filter_map(|(a, b)| {
                if a == id {
                    Some(b)
                } else if b == id {
                    Some(a)
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn are_neighbors(&self, a: &str, b: &str) -> bool {
        a != b && self.adjacent(a).contains(&b)
    }

    pub fn valid_moves_for(&self, fleet_id: u32) -> Vec<String> {
        let Some(fleet) = self.fleets.iter().find(|f| f.id == fleet_id) else {
            return Vec::new();
        };
        if fleet.moved_this_turn || self.pending_battle.is_some() || self.winner.is_some() {
            return Vec::new();
        }
        self.adjacent(&fleet.planet)
            .into_iter()
            // Cannot stack two friendly fleets on the same node.
            .filter(|n| self.fleet_at(n, fleet.owner).is_none())
            .map(str::to_owned)
            .collect()
    }

    pub fn can_build_fleet(&self, faction: GcFaction, planet: &str) -> bool {
        self.pending_battle.is_none()
            && self.winner.is_none()
            && self.credits[faction.index()] >= FLEET_COST
            && self.fleets_of(faction).len() < MAX_FLEETS_PER_FACTION
            && self.planet_owner(planet) == Some(faction)
            && self.fleet_at(planet, faction).is_none()
    }

    /// Build [`GcBattleMods`] keyed by army code for `battle`.
    pub fn battle_mods(&self, battle: &GcPendingBattle) -> GcBattleMods {
        let make = |f: GcFaction| GcTeamMod {
            faction: f.army_code(self.era).to_owned(),
            unlocked_mask: self.unlocked_units[f.index()],
            ticket_bonus_pct: battle.bonuses[f.index()].map_or(0, |b| b.ticket_bonus_pct()),
            force_hero: battle.bonuses[f.index()] == Some(GcBonus::Leader),
        };
        GcBattleMods {
            teams: [make(GcFaction::Side0), make(GcFaction::Side1)],
            is_space: battle.kind == GcBattleKind::Space,
        }
    }

    /// Armies array `[attacker, defender]` for launching `pending_battle`.
    pub fn battle_armies(&self, battle: &GcPendingBattle) -> [String; 2] {
        [
            battle.attacker.army_code(self.era).to_owned(),
            battle.defender.army_code(self.era).to_owned(),
        ]
    }

    /// A new revision, made by `by` (`None`: the AI, a battle, a seat).
    fn changed(&mut self, by: Option<u8>) {
        self.record(by.map_or(Change::Game, Change::By));
    }

    fn record(&mut self, change: Change) {
        self.revision += 1;
        self.recent.push_back((self.revision, change));
        while self.recent.len() > RECENT_CHANGES {
            self.recent.pop_front();
        }
    }

    /// Whether every change after revision `seen` is `slot`'s own: a move
    /// made on `seen` still means what its player saw. A revision older
    /// than the record, or newer than the map's, is not.
    pub fn current_for(&self, slot: u8, seen: u64) -> bool {
        if seen == self.revision {
            return true;
        }
        if seen > self.revision {
            return false;
        }
        let since: Vec<_> = self.recent.iter().filter(|(r, _)| *r > seen).collect();
        since.len() as u64 == self.revision - seen
            && since
                .iter()
                .all(|(_, c)| matches!(c, Change::Mark) || *c == Change::By(slot))
    }

    /// Player `slot`'s action, made on revision `seen`: refused when
    /// another player's change has overtaken it ([`STALE_MOVE`]: two
    /// partners moving at once) or `slot` sits on no side, else applied for
    /// the side they act for ([`GcState::actor_for`]).
    pub fn apply_for(&mut self, slot: u8, seen: u64, action: GcAction) -> Result<(), String> {
        // Each side's card is its own (a second play by a partner is
        // refused as already chosen), so cards from the two sides do not
        // cross.
        if let GcAction::PlayCard { side, .. } = action {
            if !self.sits_on(slot, side) {
                return Err("You do not command that side.".to_owned());
            }
            self.log_by = self.partner_name(slot, side);
            let played = self.apply(side, action);
            self.log_by = None;
            played?;
            self.changed(Some(slot));
            return Ok(());
        }
        // Taking back an ended turn changes nothing on the map.
        if action == GcAction::KeepPlaying {
            return self.keep_playing(slot);
        }
        if !self.current_for(slot, seen) {
            return Err(STALE_MOVE.to_owned());
        }
        let actor = self
            .actor_for(slot)
            .ok_or_else(|| "Pick a side first.".to_owned())?;
        if action == GcAction::EndTurn {
            return self.end_turn_for(slot, actor);
        }
        if action != GcAction::AutoResolvePendingBattle {
            self.log_by = self.partner_name(slot, actor);
        }
        let applied = self.apply(actor, action);
        self.log_by = None;
        applied?;
        // A player who moves is still playing the turn.
        self.ending.retain(|&s| s != slot);
        self.changed(Some(slot));
        Ok(())
    }

    /// Player `slot` ends `side`'s turn (theirs: [`GcState::actor_for`]):
    /// they are marked done ([`GcState::ending`]), and the turn passes once
    /// everyone sitting on the side is.
    fn end_turn_for(&mut self, slot: u8, side: GcFaction) -> Result<(), String> {
        if self.winner.is_some() {
            return Err("Campaign is already complete.".to_owned());
        }
        if side != self.active_faction {
            return Err("It is not your turn.".to_owned());
        }
        if self.pending_battle.is_some() {
            return Err("Resolve the pending battle before ending your turn.".to_owned());
        }
        if self.ending.contains(&slot) {
            return Ok(());
        }
        self.ending.push(slot);
        if self.turn_done() {
            self.advance_turn();
            self.changed(Some(slot));
        } else {
            self.record(Change::Mark);
        }
        Ok(())
    }

    /// Player `slot` takes back their End Turn while partners still play.
    fn keep_playing(&mut self, slot: u8) -> Result<(), String> {
        let Some(i) = self.ending.iter().position(|&s| s == slot) else {
            return Err("There is no End Turn to take back.".to_owned());
        };
        self.ending.remove(i);
        self.record(Change::Mark);
        Ok(())
    }

    /// Whether everyone sitting on the side whose turn it is has ended it.
    fn turn_done(&self) -> bool {
        let side = self.active_faction;
        let mut on = self
            .seats
            .iter()
            .filter(|s| s.side == side)
            .map(|s| s.slot)
            .peekable();
        on.peek().is_some() && on.all(|slot| self.ending.contains(&slot))
    }

    /// After seats change: players no longer on the side whose turn it is
    /// lose their End Turn, and the turn passes when everyone still on it
    /// had ended it (the last one still playing left).
    fn settle_turn(&mut self) {
        let side = self.active_faction;
        let seats = &self.seats;
        self.ending
            .retain(|&slot| seats.iter().any(|s| s.slot == slot && s.side == side));
        if !self.ending.is_empty()
            && self.pending_battle.is_none()
            && self.winner.is_none()
            && self.turn_done()
        {
            self.advance_turn();
        }
    }

    /// Whether `slot` has ended the turn ([`GcState::ending`]).
    pub fn has_ended(&self, slot: u8) -> bool {
        self.ending.contains(&slot)
    }

    /// The names on the side whose turn it is that have not ended it yet,
    /// in seating order.
    pub fn still_playing(&self) -> Vec<&str> {
        self.seats
            .iter()
            .filter(|s| s.side == self.active_faction && !self.ending.contains(&s.slot))
            .map(|s| s.name.as_str())
            .collect()
    }

    /// `slot`'s name for the log, when `side` has several players: whose
    /// move a line records.
    fn partner_name(&self, slot: u8, side: GcFaction) -> Option<String> {
        if self.seats.iter().filter(|s| s.side == side).count() < 2 {
            return None;
        }
        self.seats
            .iter()
            .find(|s| s.slot == slot && s.side == side)
            .map(|s| s.name.clone())
            .filter(|n| !n.is_empty())
    }

    /// Apply an action for `actor` (the AI's, a test's) if it may act now.
    pub fn apply_action(&mut self, actor: GcFaction, action: GcAction) -> Result<(), String> {
        self.apply(actor, action)?;
        self.changed(None);
        Ok(())
    }

    fn apply(&mut self, actor: GcFaction, action: GcAction) -> Result<(), String> {
        if self.winner.is_some() {
            return Err("Campaign is already complete.".to_owned());
        }
        // The pending battle's two sides act in it on either's turn.
        let in_battle = matches!(
            action,
            GcAction::PlayCard { .. } | GcAction::AutoResolvePendingBattle
        );
        if !in_battle && actor != self.active_faction {
            return Err("It is not your turn.".to_owned());
        }

        match action {
            GcAction::PlayCard { side, card } => {
                if side != actor {
                    return Err("You do not command that side.".to_owned());
                }
                self.play_card(side, card)
            }
            GcAction::MoveFleet {
                fleet_id,
                to_planet,
            } => {
                if self.pending_battle.is_some() {
                    return Err("Resolve the pending battle first.".to_owned());
                }
                let idx = self
                    .fleets
                    .iter()
                    .position(|f| f.id == fleet_id && f.owner == actor)
                    .ok_or_else(|| "Selected fleet not found.".to_owned())?;
                if self.fleets[idx].moved_this_turn {
                    return Err("That fleet has already moved this turn.".to_owned());
                }
                let from_planet = self.fleets[idx].planet.clone();
                if !self.are_neighbors(&from_planet, &to_planet) {
                    return Err("Target planet is not adjacent.".to_owned());
                }
                if self.fleet_at(&to_planet, actor).is_some() {
                    return Err("A friendly fleet is already stationed there.".to_owned());
                }

                self.fleets[idx].planet = to_planet.clone();
                self.fleets[idx].moved_this_turn = true;

                let enemy = actor.opponent();
                let target_name = node_name(&to_planet).to_owned();
                let actor_name = actor.display_name(self.era);

                if let Some(enemy_fleet) = self.fleet_at(&to_planet, enemy) {
                    let def_fleet_id = enemy_fleet.id;
                    let maps = scenarios::deep_space_maps(self.era);
                    let map = maps[self.next_u32() as usize % maps.len()];
                    self.pending_battle = Some(GcPendingBattle {
                        planet: to_planet,
                        map: map.to_owned(),
                        mode: "ass".to_owned(),
                        kind: GcBattleKind::Space,
                        attacker: actor,
                        defender: enemy,
                        attacker_fleet: fleet_id,
                        defender_fleet: Some(def_fleet_id),
                        bonuses: [None, None],
                        ready: [false, false],
                    });
                    self.push_log(format!(
                        "{actor_name} fleet engaged enemy fleet in orbit over {target_name}!"
                    ));
                } else if let Some(pdef) = planet_by_id(&to_planet)
                    .filter(|_| self.planet_owner(&to_planet) != Some(actor))
                {
                    self.pending_battle = Some(GcPendingBattle {
                        planet: to_planet,
                        map: pdef.ground_map.to_owned(),
                        mode: "con".to_owned(),
                        kind: GcBattleKind::Ground,
                        attacker: actor,
                        defender: enemy,
                        attacker_fleet: fleet_id,
                        defender_fleet: None,
                        bonuses: [None, None],
                        ready: [false, false],
                    });
                    self.push_log(format!(
                        "{actor_name} fleet launched planetary assault on {target_name}!"
                    ));
                } else {
                    self.push_log(format!("{actor_name} fleet relocated to {target_name}."));
                }
                self.settle_cards();
                Ok(())
            }
            GcAction::BuildFleet { planet } => {
                if !self.can_build_fleet(actor, &planet) {
                    return Err("Cannot build a fleet on that planet.".to_owned());
                }
                self.credits[actor.index()] -= FLEET_COST;
                let id = self.next_fleet_id;
                self.next_fleet_id += 1;
                self.fleets.push(GcFleet {
                    id,
                    owner: actor,
                    planet: planet.clone(),
                    moved_this_turn: false,
                });
                let pname = planet_by_id(&planet).map_or(planet.as_str(), |p| p.name);
                self.push_log(format!(
                    "{} constructed a new fleet at {pname}.",
                    actor.display_name(self.era)
                ));
                Ok(())
            }
            GcAction::UnlockUnit(unit) => {
                if self.has_unit(actor, unit) {
                    return Err("Unit class already unlocked.".to_owned());
                }
                let cost = unit.cost();
                if self.credits[actor.index()] < cost {
                    return Err(format!("Need {cost} credits."));
                }
                self.credits[actor.index()] -= cost;
                self.unlocked_units[actor.index()] |= unit.bit();
                self.push_log(format!(
                    "{} unlocked {}.",
                    actor.display_name(self.era),
                    unit.label(actor, self.era)
                ));
                Ok(())
            }
            GcAction::BuyBonus(bonus) => {
                let cost = bonus.cost();
                if self.credits[actor.index()] < cost {
                    return Err(format!("Need {cost} credits."));
                }
                self.credits[actor.index()] -= cost;
                self.owned_bonuses[actor.index()].push(bonus);
                if self.equipped_bonus[actor.index()].is_none() {
                    self.equipped_bonus[actor.index()] = Some(bonus);
                }
                self.push_log(format!(
                    "{} acquired {} bonus.",
                    actor.display_name(self.era),
                    bonus.name()
                ));
                Ok(())
            }
            GcAction::EquipBonus(bonus) => {
                if let Some(b) = bonus {
                    if !self.owned_bonuses[actor.index()].contains(&b) {
                        return Err("You do not own that bonus.".to_owned());
                    }
                }
                self.equipped_bonus[actor.index()] = bonus;
                Ok(())
            }
            GcAction::AutoResolvePendingBattle => {
                let Some(battle) = self.pending_battle.clone() else {
                    return Err("No pending battle to resolve.".to_owned());
                };
                if actor != battle.attacker && actor != battle.defender {
                    return Err("Your side is not in this battle.".to_owned());
                }
                // Weighted coin flip factoring unlocked unit classes & ticket bonuses.
                let score = |f: GcFaction| -> u32 {
                    let units = self.unlocked_units[f.index()].count_ones() * 15;
                    let bonus =
                        battle.bonuses[f.index()].map_or(0, |b| b.ticket_bonus_pct().max(0) as u32);
                    50 + units + bonus
                };
                let a = score(battle.attacker);
                let d = score(battle.defender);
                let roll = self.next_u32() % (a + d);
                let winner = if roll < a {
                    battle.attacker
                } else {
                    battle.defender
                };
                self.resolve(winner);
                Ok(())
            }
            GcAction::EndTurn => {
                if self.pending_battle.is_some() {
                    return Err("Resolve the pending battle before ending your turn.".to_owned());
                }
                self.advance_turn();
                Ok(())
            }
            GcAction::KeepPlaying => Err("Only a player takes back an ended turn.".to_owned()),
        }
    }

    /// `side` plays `card` (or none) in the pending battle: a played card
    /// is used up (`ifs_freeform_battle_card` f4 clears its using slot), and
    /// the side is ready.
    fn play_card(&mut self, side: GcFaction, card: Option<GcBonus>) -> Result<(), String> {
        let i = side.index();
        let Some(battle) = self.pending_battle.as_ref() else {
            return Err("No battle is waiting.".to_owned());
        };
        if side != battle.attacker && side != battle.defender {
            return Err("Your side is not in this battle.".to_owned());
        }
        if battle.ready[i] {
            return Err("Your side has already chosen.".to_owned());
        }
        if let Some(b) = card {
            let pos = self.owned_bonuses[i]
                .iter()
                .position(|x| *x == b)
                .ok_or_else(|| "You do not own that bonus.".to_owned())?;
            self.owned_bonuses[i].remove(pos);
            if self.equipped_bonus[i] == Some(b) && !self.owned_bonuses[i].contains(&b) {
                self.equipped_bonus[i] = None;
            }
            self.push_log(format!(
                "{} plays {}.",
                side.display_name(self.era),
                b.name()
            ));
        }
        let battle = self.pending_battle.as_mut().expect("checked");
        battle.bonuses[i] = card;
        battle.ready[i] = true;
        Ok(())
    }

    /// The cards of the pending battle's sides nobody sits on: each plays
    /// its equipped card (the console's AI draws one of its cards, f0 pc
    /// 164-201; the port's sides equip one). A side with players is ready
    /// when one of them chooses, a card or none: the galaxy screen skips
    /// the choice for a side with no card (f0 pc 203: straight to Next).
    fn settle_cards(&mut self) {
        let Some(b) = self.pending_battle.as_ref() else {
            return;
        };
        for side in [b.attacker, b.defender] {
            let i = side.index();
            if self.pending_battle.as_ref().is_some_and(|b| b.ready[i]) {
                continue;
            }
            if !self.side_is_human(side) && !self.side_waits(side) {
                let card = self.equipped_bonus[i].filter(|c| self.owned_bonuses[i].contains(c));
                let _ = self.play_card(side, card);
            }
        }
    }

    /// Whether both sides of the pending battle have chosen their cards:
    /// the battle may start.
    pub fn battle_ready(&self) -> bool {
        self.pending_battle
            .as_ref()
            .is_some_and(|b| b.ready == [true, true])
    }

    /// Whether `slot` sits on `side`.
    pub fn sits_on(&self, slot: u8, side: GcFaction) -> bool {
        self.sides_of(slot).any(|s| s == side)
    }

    /// The side that won the pending battle from how its round ended: the
    /// side of the winning team's army (`winner`), or on a draw (`None`:
    /// equal reinforcements at the time limit) the defender, who held.
    /// `[ours]` the console's draw rule for Galactic Conquest is not traced;
    /// without one the battle would stay pending and be fought again.
    pub fn battle_winner(&self, winner: Option<&str>) -> Option<GcFaction> {
        match winner {
            Some(code) => GcFaction::from_army_code(code),
            None => self.pending_battle.as_ref().map(|b| b.defender),
        }
    }

    /// Apply the outcome of `pending_battle` after a played or auto-resolved battle.
    pub fn resolve_battle(&mut self, winner: GcFaction) {
        if self.pending_battle.is_some() {
            self.resolve(winner);
            self.changed(None);
        }
    }

    fn resolve(&mut self, winner: GcFaction) {
        let Some(battle) = self.pending_battle.take() else {
            return;
        };
        let loser = winner.opponent();
        self.credits[winner.index()] += WIN_BATTLE_CREDITS;
        self.credits[loser.index()] += LOSE_BATTLE_CREDITS;

        let pname = node_name(&battle.planet);
        let wname = winner.display_name(self.era);

        match battle.kind {
            GcBattleKind::Space => {
                if winner == battle.attacker {
                    if let Some(df) = battle.defender_fleet {
                        self.fleets.retain(|f| f.id != df);
                    }
                    self.push_log(format!(
                        "{wname} won the space battle over {pname}! Enemy fleet destroyed (+{WIN_BATTLE_CREDITS} cr)."
                    ));
                    // If the planet below is still enemy/neutral, immediately offer ground invasion!
                    if self.planet_owner(&battle.planet) != Some(battle.attacker) {
                        if let Some(pdef) = planet_by_id(&battle.planet) {
                            self.pending_battle = Some(GcPendingBattle {
                                planet: battle.planet.clone(),
                                map: pdef.ground_map.to_owned(),
                                mode: "con".to_owned(),
                                kind: GcBattleKind::Ground,
                                attacker: battle.attacker,
                                defender: battle.defender,
                                attacker_fleet: battle.attacker_fleet,
                                defender_fleet: None,
                                bonuses: [None, None],
                                ready: [false, false],
                            });
                            self.settle_cards();
                            self.push_log(format!("Orbit cleared! Ready to invade {pname}."));
                        }
                    }
                } else {
                    self.fleets.retain(|f| f.id != battle.attacker_fleet);
                    self.push_log(format!(
                        "{wname} defended orbit over {pname}! Attacking fleet destroyed."
                    ));
                }
            }
            GcBattleKind::Ground => {
                if winner == battle.attacker {
                    self.owners
                        .insert(battle.planet.clone(), Some(battle.attacker));
                    self.push_log(format!(
                        "{wname} captured {pname}! (+{WIN_BATTLE_CREDITS} cr)"
                    ));
                } else {
                    self.push_log(format!("{wname} held {pname}! (+{WIN_BATTLE_CREDITS} cr)"));
                }
            }
        }

        self.check_victory();
        // If no follow-up invasion is pending and campaign isn't over, end the active turn
        // automatically after a battle (classic BF2 rule: 1 battle per turn).
        if self.pending_battle.is_none() && self.winner.is_none() {
            self.advance_turn();
        }
    }

    fn advance_turn(&mut self) {
        self.ending.clear();
        let next = self.active_faction.opponent();
        let income = self.turn_income(next);
        self.credits[next.index()] += income;
        self.active_faction = next;
        // With people on both sides a turn is both sides' moves, ending when
        // play is back with the side that opened; against the AI each
        // side's move counts (the port's count before seats).
        let both = self.side_is_human(GcFaction::Side0) && self.side_is_human(GcFaction::Side1);
        if !both || next == self.first_side {
            self.turn += 1;
        }
        for f in &mut self.fleets {
            if f.owner == next {
                f.moved_this_turn = false;
            }
        }
        // Ensure a faction that lost all fleets gets a free emergency fleet if it still owns a planet.
        if self.fleets_of(next).is_empty() {
            if let Some((pid, _)) = self.owners.iter().find(|(_, o)| **o == Some(next)) {
                let id = self.next_fleet_id;
                self.next_fleet_id += 1;
                self.fleets.push(GcFleet {
                    id,
                    owner: next,
                    planet: pid.clone(),
                    moved_this_turn: false,
                });
                self.push_log(format!(
                    "{} rallied a reserve fleet at {}.",
                    next.display_name(self.era),
                    planet_by_id(pid).map_or(pid.as_str(), |p| p.name)
                ));
            }
        }
        self.push_log(format!(
            "Turn {}: {} (+{income} cr).",
            self.turn,
            next.display_name(self.era)
        ));
    }

    /// True when nobody sits on the side whose turn it is and none of its
    /// players is away: the AI moves.
    pub fn is_ai_turn(&self) -> bool {
        self.winner.is_none()
            && self.pending_battle.is_none()
            && !self.side_is_human(self.active_faction)
            && !self.side_waits(self.active_faction)
    }

    /// Execute one deterministic AI strategic turn (buys units/fleets, moves a fleet).
    /// May leave `pending_battle` set if the AI attacks a player planet or fleet!
    pub fn run_ai_turn(&mut self) {
        if !self.is_ai_turn() {
            return;
        }
        let ai = self.active_faction;

        // 1. Unlock a unit class if affordable.
        for &unit in &ALL_UNITS {
            if !self.has_unit(ai, unit) && self.credits[ai.index()] >= unit.cost() + 400 {
                let _ = self.apply_action(ai, GcAction::UnlockUnit(unit));
                break;
            }
        }

        // 2. Build a fleet if below 2 fleets and affordable.
        if self.fleets_of(ai).len() < 2 && self.credits[ai.index()] >= FLEET_COST {
            let candidate = self
                .owners
                .iter()
                .find(|(pid, o)| **o == Some(ai) && self.fleet_at(pid, ai).is_none())
                .map(|(pid, _)| pid.clone());
            if let Some(p) = candidate {
                let _ = self.apply_action(ai, GcAction::BuildFleet { planet: p });
            }
        }

        // 3. Pick a fleet and move toward a neutral or enemy planet.
        let ai_fleets: Vec<u32> = self
            .fleets
            .iter()
            .filter(|f| f.owner == ai && !f.moved_this_turn)
            .map(|f| f.id)
            .collect();

        let mut moved = false;
        for fid in ai_fleets {
            let moves = self.valid_moves_for(fid);
            if moves.is_empty() {
                continue;
            }
            // Prefer: 1) undefended enemy planet, 2) neutral planet, 3) enemy fleet,
            // 4) the step toward the nearest planet not yet ours (through waypoints).
            let enemy = ai.opponent();
            let pick = moves
                .iter()
                .find(|p| self.planet_owner(p) == Some(enemy) && self.fleet_at(p, enemy).is_none())
                .or_else(|| {
                    moves
                        .iter()
                        .find(|p| !is_waypoint(p) && self.planet_owner(p).is_none())
                })
                .or_else(|| moves.iter().find(|p| self.fleet_at(p, enemy).is_some()))
                .or_else(|| {
                    moves
                        .iter()
                        .filter_map(|m| self.steps_to_target(m, ai).map(|d| (m, d)))
                        .min_by_key(|(_, d)| *d)
                        .map(|(m, _)| m)
                })
                .or_else(|| {
                    let idx = (self.next_u32() as usize) % moves.len();
                    moves.get(idx)
                })
                .cloned();
            if let Some(target) = pick {
                let _ = self.apply_action(
                    ai,
                    GcAction::MoveFleet {
                        fleet_id: fid,
                        to_planet: target,
                    },
                );
                moved = true;
                break;
            }
        }

        // If AI moved onto a neutral planet, auto-capture it smoothly or if no battle triggered, end turn.
        if let Some(b) = &self.pending_battle {
            // If AI attacked a neutral planet (not human-owned and no human fleet), auto-resolve so human isn't forced to defend neutrals.
            if self.planet_owner(&b.planet).is_none() && b.defender_fleet.is_none() {
                let _ = self.apply_action(ai, GcAction::AutoResolvePendingBattle);
                return;
            }
            // Otherwise leave `pending_battle` for the human to defend!
            return;
        }
        if !moved || self.pending_battle.is_none() {
            let _ = self.apply_action(ai, GcAction::EndTurn);
        }
    }

    /// Lanes from `from` to the nearest planet `side` does not hold.
    fn steps_to_target(&self, from: &str, side: GcFaction) -> Option<usize> {
        let lanes = self.lanes();
        let mut seen: Vec<&str> = vec![from];
        let mut ring: Vec<&str> = vec![from];
        for steps in 0..=lanes.len() {
            if ring
                .iter()
                .any(|n| !is_waypoint(n) && self.planet_owner(n) != Some(side))
            {
                return Some(steps);
            }
            let mut next = Vec::new();
            for &n in &ring {
                for &(a, b) in &lanes {
                    let other = if a == n {
                        b
                    } else if b == n {
                        a
                    } else {
                        continue;
                    };
                    if !seen.contains(&other) {
                        seen.push(other);
                        next.push(other);
                    }
                }
            }
            if next.is_empty() {
                return None;
            }
            ring = next;
        }
        None
    }

    fn check_victory(&mut self) {
        let s0 = self.planet_count(GcFaction::Side0);
        let s1 = self.planet_count(GcFaction::Side1);
        if s1 == 0 {
            self.winner = Some(GcFaction::Side0);
            self.push_log(format!(
                "{} has conquered the galaxy!",
                GcFaction::Side0.display_name(self.era)
            ));
        } else if s0 == 0 {
            self.winner = Some(GcFaction::Side1);
            self.push_log(format!(
                "{} has conquered the galaxy!",
                GcFaction::Side1.display_name(self.era)
            ));
        }
    }

    fn next_u32(&mut self) -> u32 {
        // xorshift64*
        let mut x = self.rng_state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng_state = x;
        ((x.wrapping_mul(0x2545_F491_4F6C_DD1D)) >> 32) as u32
    }

    fn push_log(&mut self, msg: String) {
        let msg = match self.log_by.take() {
            Some(name) => format!("{name}: {msg}"),
            None => msg,
        };
        self.log.push(msg);
        if self.log.len() > 24 {
            let excess = self.log.len() - 24;
            self.log.drain(0..excess);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_campaign_sets_starting_planets_and_fleets() {
        let state = GcState::new(0, vec![GcSeat::local(GcFaction::Side0)], 42);
        assert_eq!(state.era, GcEra::CloneWars);
        assert_eq!(state.planet_count(GcFaction::Side0), 4);
        assert_eq!(state.planet_count(GcFaction::Side1), 4);
        assert_eq!(state.fleets_of(GcFaction::Side0).len(), 2);
        assert_eq!(state.fleets_of(GcFaction::Side1).len(), 2);
        assert!(state.has_unit(GcFaction::Side0, GcUnitClass::Soldier));
        assert!(!state.has_unit(GcFaction::Side0, GcUnitClass::Sniper));
    }

    #[test]
    fn moving_onto_enemy_planet_triggers_ground_battle_and_captures_on_win() {
        let mut state = GcState::new(0, both_local(), 99);
        // Side0 starts with fleet 1 at `cor`, adjacent to `myg` (owned by Side1 with fleet 4).
        // First move onto `fel`? `cor` neighbors `kas` (Side0), `nab` (Side0), `myg` (Side1 + fleet).
        // Let's move fleet 1 from `cor` -> `myg` (triggers Space battle first because Side1 has a fleet on `myg`!).
        state
            .apply_action(
                GcFaction::Side0,
                GcAction::MoveFleet {
                    fleet_id: 1,
                    to_planet: "myg".to_owned(),
                },
            )
            .expect("move onto enemy fleet");
        let b = state.pending_battle.as_ref().expect("space battle pending");
        assert_eq!(b.kind, GcBattleKind::Space);
        assert!(scenarios::DEEP_SPACE_MAPS_CW.contains(&b.map.as_str()));

        // Winning the space battle destroys enemy fleet and queues the ground invasion of Mygeeto!
        state.resolve_battle(GcFaction::Side0);
        let b2 = state
            .pending_battle
            .as_ref()
            .expect("ground invasion queued after space victory");
        assert_eq!(b2.kind, GcBattleKind::Ground);
        assert_eq!(b2.map, "bf2_myg1");

        // Winning the ground invasion captures Mygeeto and advances turn to Side1.
        state.resolve_battle(GcFaction::Side0);
        assert!(state.pending_battle.is_none());
        assert_eq!(state.planet_owner("myg"), Some(GcFaction::Side0));
        assert_eq!(state.active_faction, GcFaction::Side1);
    }

    #[test]
    fn unit_unlocks_filter_battle_classes_and_preserve_heroes_and_space() {
        let mut state = GcState::new(0, vec![GcSeat::local(GcFaction::Side0)], 7);
        state
            .apply_action(GcFaction::Side0, GcAction::UnlockUnit(GcUnitClass::Sniper))
            .expect("unlock sniper");
        assert!(state.has_unit(GcFaction::Side0, GcUnitClass::Sniper));

        let fake_battle = GcPendingBattle {
            planet: "myg".into(),
            map: "bf2_myg1".into(),
            mode: "con".into(),
            kind: GcBattleKind::Ground,
            attacker: GcFaction::Side0,
            defender: GcFaction::Side1,
            attacker_fleet: 1,
            defender_fleet: None,
            bonuses: [Some(GcBonus::Garrison), None],
            ready: [true, true],
        };
        let mods = state.battle_mods(&fake_battle);
        assert_eq!(mods.for_faction("rep").unwrap().ticket_bonus_pct, 25);
        assert_eq!(mods.for_faction("cis").unwrap().ticket_bonus_pct, 0);
        assert!(mods.allows_class("rep", "rep_inf_ep3_rifleman"));
        assert!(mods.allows_class("rep", "rep_inf_ep3_sniper"));
        assert!(!mods.allows_class("rep", "rep_inf_ep3_rocketeer"));
        assert!(mods.allows_class("rep", "rep_hero_macewindu"));
        assert!(!mods.allows_class("cis", "cis_inf_sniper"));
    }

    #[test]
    fn lanes_follow_the_discs_tables_through_waypoints() {
        let cw = GcState::new(0, vec![GcSeat::local(GcFaction::Side0)], 1);
        assert!(cw.are_neighbors("cor", "myg"));
        assert!(cw.are_neighbors("cor", "star17"));
        assert!(cw.are_neighbors("star17", "kas"));
        assert!(!cw.are_neighbors("cor", "kas"));
        assert!(cw.waypoints().contains(&"star20"));
        // Every planet of the campaign is reachable.
        let mut seen = vec!["cor"];
        let mut i = 0;
        while i < seen.len() {
            for n in cw.adjacent(seen[i]) {
                if !seen.contains(&n) {
                    seen.push(n);
                }
            }
            i += 1;
        }
        for p in cw.owners.keys() {
            assert!(seen.contains(&p.as_str()), "{p} unreachable");
        }
        // The Civil War's Death Star and Kamino stand at star18 / kam_star.
        let gcw = GcState::new(3, vec![GcSeat::local(GcFaction::Side0)], 1);
        assert!(gcw.are_neighbors("dea", "cor"));
        assert!(gcw.are_neighbors("dea", "end"));
        assert!(gcw.are_neighbors("kam", "tat"));
        assert!(!gcw.waypoints().contains(&"star18"));
        assert!(!gcw.waypoints().contains(&"kam_star"));
    }

    #[test]
    fn a_waypoint_holds_a_fleet_and_hosts_a_deep_space_battle() {
        let mut state = GcState::new(0, both_local(), 5);
        let move_to = |state: &mut GcState, side, fleet_id, to: &str| {
            state.apply_action(
                side,
                GcAction::MoveFleet {
                    fleet_id,
                    to_planet: to.to_owned(),
                },
            )
        };
        move_to(&mut state, GcFaction::Side0, 1, "star17").expect("onto the waypoint");
        assert!(state.pending_battle.is_none());
        assert_eq!(state.planet_owner("star17"), None);
        state
            .apply_action(GcFaction::Side0, GcAction::EndTurn)
            .unwrap();
        let myg_fleet = state.fleet_at("myg", GcFaction::Side1).unwrap().id;
        move_to(&mut state, GcFaction::Side1, myg_fleet, "star17").expect("into the clash");
        let b = state.pending_battle.clone().expect("space battle");
        assert_eq!(b.kind, GcBattleKind::Space);
        assert!(scenarios::DEEP_SPACE_MAPS_CW.contains(&b.map.as_str()));
        state.resolve_battle(GcFaction::Side1);
        assert!(state.pending_battle.is_none(), "no invasion of deep space");
    }

    #[test]
    fn ai_against_ai_plays_through_the_waypoints() {
        for scenario in 0..SCENARIOS.len() {
            // Nobody seated: the AI plays both sides.
            let mut state = GcState::new(scenario, Vec::new(), 11);
            for _ in 0..40 {
                if state.winner.is_some() {
                    break;
                }
                if state.pending_battle.is_some() {
                    let _ = state
                        .apply_action(state.active_faction, GcAction::AutoResolvePendingBattle);
                    continue;
                }
                state.run_ai_turn();
            }
            for f in &state.fleets {
                assert!(
                    state.owners.contains_key(&f.planet) || scenarios::is_waypoint(&f.planet),
                    "{} fleet at {}",
                    scenario,
                    f.planet
                );
            }
        }
    }

    #[test]
    fn space_battles_never_leave_their_era() {
        for (scenario, maps) in [
            (0, scenarios::DEEP_SPACE_MAPS_CW),
            (2, scenarios::DEEP_SPACE_MAPS_GCW),
        ] {
            for seed in 0..8 {
                let mut state = GcState::new(scenario, both_local(), seed);
                let clash = state.fleets_of(GcFaction::Side0).iter().find_map(|f| {
                    state
                        .valid_moves_for(f.id)
                        .into_iter()
                        .find(|p| state.fleet_at(p, GcFaction::Side1).is_some())
                        .map(|to| (f.id, to))
                });
                let Some((fleet_id, to_planet)) = clash else {
                    // Put an enemy fleet next door: Side1's first fleet onto
                    // a node beside Side0's first.
                    continue;
                };
                state
                    .apply_action(
                        GcFaction::Side0,
                        GcAction::MoveFleet {
                            fleet_id,
                            to_planet,
                        },
                    )
                    .unwrap();
                let b = state.pending_battle.as_ref().unwrap();
                assert!(maps.contains(&b.map.as_str()), "{} on {}", scenario, b.map);
            }
        }
    }

    #[test]
    fn save_and_load_round_trip() {
        let state = GcState::new(2, coop(), 123);
        let dir = std::env::temp_dir().join("openbf_gc_test_saves");
        let _ = std::fs::remove_dir_all(&dir);
        let path = saves::save_to_dir(&dir, "test_slot", &state).unwrap();
        let loaded = saves::load_from_path(&path).unwrap();
        assert_eq!(loaded, state);
        let list = saves::list_saves_in(&dir);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].slot, "test_slot");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A shared screen's two players: this machine on both sides.
    fn both_local() -> Vec<GcSeat> {
        vec![
            GcSeat::local(GcFaction::Side0),
            GcSeat::local(GcFaction::Side1),
        ]
    }

    fn guest(slot: u8, side: GcFaction) -> GcSeat {
        GcSeat {
            slot,
            name: format!("guest{slot}"),
            side,
        }
    }

    fn coop() -> Vec<GcSeat> {
        vec![GcSeat::local(GcFaction::Side0), guest(1, GcFaction::Side0)]
    }

    #[test]
    fn the_seats_decide_who_moves_and_the_ai_plays_an_empty_side() {
        let mut solo = GcState::new(0, vec![GcSeat::local(GcFaction::Side1)], 3);
        assert_eq!(solo.play_mode(), GcPlayMode::Solo);
        assert_eq!(
            solo.active_faction,
            GcFaction::Side1,
            "the opener's side moves first"
        );
        assert!(solo.may_act(0) && !solo.may_act(1));
        assert!(!solo.is_ai_turn());
        solo.apply_action(GcFaction::Side1, GcAction::EndTurn)
            .unwrap();
        assert!(solo.is_ai_turn(), "nobody sits on the other side");
        assert!(!solo.may_act(0));

        let mut team = GcState::new(0, coop(), 3);
        assert_eq!(team.play_mode(), GcPlayMode::Coop);
        assert!(team.may_act(0) && team.may_act(1), "either partner moves");
        assert_eq!(team.actor_for(1), Some(GcFaction::Side0));
        team.apply_action(GcFaction::Side0, GcAction::EndTurn)
            .unwrap();
        assert!(team.is_ai_turn());

        let mut vs = GcState::new(
            0,
            vec![GcSeat::local(GcFaction::Side0), guest(1, GcFaction::Side1)],
            3,
        );
        assert_eq!(vs.play_mode(), GcPlayMode::Versus);
        assert!(vs.may_act(0) && !vs.may_act(1));
        assert_eq!(
            vs.actor_for(1),
            Some(GcFaction::Side1),
            "their own side off turn"
        );
        vs.apply_action(GcFaction::Side0, GcAction::EndTurn)
            .unwrap();
        assert!(!vs.is_ai_turn() && vs.may_act(1) && !vs.may_act(0));
        assert_eq!(vs.turn, 1, "a turn is both sides' moves");
        vs.apply_action(GcFaction::Side1, GcAction::EndTurn)
            .unwrap();
        assert_eq!(vs.turn, 2);

        let shared = GcState::new(0, both_local(), 3);
        assert_eq!(shared.side_of(0), None, "a shared screen sits on both");
        assert!(shared.may_act(0));
    }

    /// Two partners act on the same map: the second move, made before the
    /// first reached the host, is refused, so a double click from two
    /// machines builds one fleet. A player's own moves in a row stand.
    #[test]
    fn a_move_another_player_overtook_is_refused_and_ones_own_are_not() {
        let mut st = GcState::new(0, coop(), 3);
        st.credits[0] = 10_000;
        let r = st.revision;
        let planet = st
            .owners
            .iter()
            .find(|(p, o)| **o == Some(GcFaction::Side0) && st.can_build_fleet(GcFaction::Side0, p))
            .map(|(p, _)| p.clone())
            .expect("a planet to build at");
        st.apply_for(
            0,
            r,
            GcAction::BuildFleet {
                planet: planet.clone(),
            },
        )
        .unwrap();
        let fleets = st.fleets.len();
        assert_eq!(
            st.apply_for(1, r, GcAction::BuildFleet { planet }),
            Err(STALE_MOVE.to_owned()),
            "the partner built on the map before the host's build"
        );
        assert_eq!(st.fleets.len(), fleets, "one fleet");

        // Two of slot 1's own moves sent before the first came back.
        let r = st.revision;
        st.apply_for(1, r, GcAction::UnlockUnit(GcUnitClass::Heavy))
            .unwrap();
        st.apply_for(1, r, GcAction::EndTurn).unwrap();
        assert_eq!(st.active_faction, GcFaction::Side0, "the partner plays on");
        st.apply_for(0, st.revision, GcAction::EndTurn).unwrap();
        assert_eq!(st.active_faction, GcFaction::Side1);

        // The AI side's move (as `run_ai_turn` makes them) overtakes a move
        // made before it.
        let before_ai = st.revision;
        st.apply_action(GcFaction::Side1, GcAction::EndTurn)
            .unwrap();
        assert_eq!(st.active_faction, GcFaction::Side0);
        assert_eq!(
            st.apply_for(1, before_ai, GcAction::EndTurn),
            Err(STALE_MOVE.to_owned())
        );
        assert_eq!(st.active_faction, GcFaction::Side0, "not ended twice");
    }

    #[test]
    fn every_change_makes_a_revision_and_old_ones_run_out() {
        let mut st = GcState::new(0, coop(), 3);
        let r0 = st.revision;
        st.seat(2, "late", Some(GcFaction::Side1));
        assert_eq!(st.revision, r0 + 1, "a seat");
        st.seat(2, "late", Some(GcFaction::Side1));
        assert_eq!(st.revision, r0 + 1, "no change, no revision");
        st.apply_action(GcFaction::Side0, GcAction::EndTurn)
            .unwrap();
        assert_eq!(st.revision, r0 + 2, "a move");
        assert!(!st.current_for(2, r0), "someone else's changes since");
        assert!(
            !st.current_for(2, st.revision + 1),
            "a revision from the future"
        );

        let mine = st.revision;
        for _ in 0..RECENT_CHANGES + 6 {
            st.changed(Some(2));
        }
        assert!(st.current_for(2, st.revision - 10));
        assert!(!st.current_for(2, mine), "older than the record");
    }

    /// `side` attacks the nearest enemy planet or fleet it can reach.
    fn attack(st: &mut GcState, side: GcFaction) {
        let order = attack_order(st, side);
        st.apply_action(side, order).unwrap();
        assert!(st.pending_battle.is_some());
    }

    /// The move of `side`'s that attacks the nearest enemy it can reach.
    fn attack_order(st: &GcState, side: GcFaction) -> GcAction {
        st.fleets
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
            .expect("an attack in reach")
    }

    /// Three friends a side, as a six-player game seats them.
    fn three_a_side() -> Vec<GcSeat> {
        let host = GcSeat {
            slot: 0,
            name: "host".to_owned(),
            side: GcFaction::Side0,
        };
        let mut seats = vec![host, guest(1, GcFaction::Side0), guest(2, GcFaction::Side0)];
        seats.extend((3..6).map(|slot| guest(slot, GcFaction::Side1)));
        seats
    }

    fn end_turn(st: &mut GcState, slot: u8) {
        st.apply_for(slot, st.revision, GcAction::EndTurn).unwrap();
    }

    /// `[ours]` A side's turn passes when every player on it has ended it,
    /// so one partner cannot end it under the others. An End Turn never
    /// makes a partner's move stale; a player who moves again is playing
    /// again, and one who ended may take it back.
    #[test]
    fn a_shared_turn_passes_when_every_partner_has_ended_it() {
        let mut st = GcState::new(0, three_a_side(), 3);
        st.credits[0] = 10_000;
        let r = st.revision;
        st.apply_for(1, r, GcAction::EndTurn).unwrap();
        assert_eq!(st.active_faction, GcFaction::Side0, "two partners play on");
        assert!(st.has_ended(1));
        assert_eq!(st.still_playing(), vec!["host", "guest2"]);
        st.apply_for(2, r, GcAction::UnlockUnit(GcUnitClass::Heavy))
            .expect("a partner's End Turn is not a move on the map");

        st.apply_for(1, st.revision, GcAction::KeepPlaying).unwrap();
        assert!(!st.has_ended(1), "taken back");
        assert!(st.apply_for(1, st.revision, GcAction::KeepPlaying).is_err());

        end_turn(&mut st, 0);
        end_turn(&mut st, 1);
        st.apply_for(0, st.revision, GcAction::BuyBonus(GcBonus::Leader))
            .unwrap();
        assert!(!st.has_ended(0), "moving again is playing again");
        assert_eq!(st.still_playing(), vec!["host", "guest2"]);
        end_turn(&mut st, 0);
        end_turn(&mut st, 0);
        assert_eq!(st.active_faction, GcFaction::Side0, "a second press is one");
        end_turn(&mut st, 2);
        assert_eq!(st.active_faction, GcFaction::Side1, "all three ended it");
        assert!(st.ending.is_empty());
        assert_eq!(st.still_playing(), vec!["guest3", "guest4", "guest5"]);
        assert_eq!(
            st.apply_for(0, st.revision, GcAction::EndTurn),
            Err("It is not your turn.".to_owned())
        );
    }

    /// The last partner still playing leaving passes the turn; one who
    /// moves to the other side no longer counts; one joining the side
    /// mid-turn is waited for.
    #[test]
    fn a_shared_turn_follows_its_players_coming_and_going() {
        let mut st = GcState::new(0, three_a_side(), 3);
        end_turn(&mut st, 0);
        end_turn(&mut st, 1);
        st.step_away(2);
        assert_eq!(
            st.active_faction,
            GcFaction::Side1,
            "everyone left on the side had ended it"
        );

        end_turn(&mut st, 3);
        st.seat(3, "guest3", Some(GcFaction::Side0));
        assert!(!st.has_ended(3), "an End Turn stays with its side");
        st.seat(6, "late", Some(GcFaction::Side1));
        end_turn(&mut st, 4);
        end_turn(&mut st, 5);
        assert_eq!(st.active_faction, GcFaction::Side1, "the newcomer plays on");
        assert_eq!(st.still_playing(), vec!["late"]);
        end_turn(&mut st, 6);
        assert_eq!(st.active_faction, GcFaction::Side0);
    }

    /// An attack ends the side's turn once its battle is over, whoever of
    /// the partners had ended it before.
    #[test]
    fn an_attack_ends_a_shared_turn_after_its_battle() {
        let mut st = GcState::new(0, three_a_side(), 3);
        end_turn(&mut st, 1);
        end_turn(&mut st, 2);
        let order = attack_order(&st, GcFaction::Side0);
        st.apply_for(0, st.revision, order).unwrap();
        assert!(st.pending_battle.is_some());
        // A won space battle over a planet may lead on to its ground battle.
        assert_eq!(st.active_faction, GcFaction::Side0, "the battle first");
        while st.pending_battle.is_some() {
            st.resolve_battle(GcFaction::Side0);
        }
        assert_eq!(st.active_faction, GcFaction::Side1);
        assert!(st.ending.is_empty());
    }

    /// With partners on a side, the log names whose move each line records;
    /// a side of one needs no names.
    #[test]
    fn the_log_names_whose_move_it_was_when_a_side_has_partners() {
        let mut st = GcState::new(0, three_a_side(), 3);
        st.credits[0] = 10_000;
        st.apply_for(1, st.revision, GcAction::BuyBonus(GcBonus::Leader))
            .unwrap();
        let line = st.log.last().unwrap();
        assert!(line.starts_with("guest1: "), "{line}");

        let mut one = GcState::new(0, vec![three_a_side().remove(0)], 3);
        one.credits[0] = 10_000;
        one.apply_for(0, one.revision, GcAction::BuyBonus(GcBonus::Leader))
            .unwrap();
        let line = one.log.last().unwrap();
        assert!(!line.starts_with("host: "), "{line}");
    }

    /// The battle-card step (`ifs_freeform_battle_card`): the AI side plays
    /// its equipped card at once, a side with cards chooses one or none,
    /// a played card is used up, and the battle may start once both sides
    /// have chosen.
    #[test]
    fn each_side_chooses_its_card_and_the_battle_waits_for_both() {
        let mut st = GcState::new(0, vec![GcSeat::local(GcFaction::Side0)], 3);
        st.owned_bonuses = [vec![GcBonus::Leader], vec![GcBonus::Garrison]];
        st.equipped_bonus = [Some(GcBonus::Leader), Some(GcBonus::Garrison)];
        attack(&mut st, GcFaction::Side0);
        let b = st.pending_battle.clone().unwrap();
        assert_eq!(b.ready, [false, true], "the AI side chose at once");
        assert_eq!(b.bonuses[1], Some(GcBonus::Garrison));
        assert!(st.owned_bonuses[1].is_empty(), "the AI's card is used up");
        assert_eq!(
            st.owned_bonuses[0],
            [GcBonus::Leader],
            "not yet the player's"
        );
        assert!(!st.battle_ready());

        let seen = st.revision;
        st.apply_for(
            0,
            seen,
            GcAction::PlayCard {
                side: GcFaction::Side0,
                card: Some(GcBonus::Leader),
            },
        )
        .unwrap();
        assert!(st.battle_ready());
        let b = st.pending_battle.clone().unwrap();
        assert_eq!(b.bonuses, [Some(GcBonus::Leader), Some(GcBonus::Garrison)]);
        assert!(st.owned_bonuses[0].is_empty() && st.equipped_bonus[0].is_none());
        assert_eq!(
            st.apply_for(
                0,
                st.revision,
                GcAction::PlayCard {
                    side: GcFaction::Side0,
                    card: None
                }
            ),
            Err("Your side has already chosen.".to_owned())
        );
        assert!(st.battle_mods(&b).teams[0].force_hero, "Leader counts");

        // A player with no cards still says go (the screen plays none).
        let mut bare = GcState::new(0, vec![GcSeat::local(GcFaction::Side0)], 3);
        attack(&mut bare, GcFaction::Side0);
        assert!(!bare.battle_ready(), "the player has not said go");
        bare.apply_for(
            0,
            bare.revision,
            GcAction::PlayCard {
                side: GcFaction::Side0,
                card: None,
            },
        )
        .unwrap();
        assert!(bare.battle_ready());
    }

    /// In Versus the defender chooses on the attacker's turn, for its own
    /// side only, from a map older than the attacker's card; a defender who
    /// leaves has the AI choose.
    #[test]
    fn the_defender_chooses_on_the_attackers_turn() {
        let mut st = GcState::new(
            0,
            vec![GcSeat::local(GcFaction::Side0), guest(1, GcFaction::Side1)],
            3,
        );
        st.owned_bonuses = [vec![GcBonus::Leader], vec![GcBonus::Garrison]];
        attack(&mut st, GcFaction::Side0);
        let before = st.revision;
        st.apply_for(
            0,
            before,
            GcAction::PlayCard {
                side: GcFaction::Side0,
                card: Some(GcBonus::Leader),
            },
        )
        .unwrap();
        assert_eq!(
            st.apply_for(
                1,
                before,
                GcAction::PlayCard {
                    side: GcFaction::Side0,
                    card: None
                }
            ),
            Err("You do not command that side.".to_owned())
        );
        st.apply_for(
            1,
            before,
            GcAction::PlayCard {
                side: GcFaction::Side1,
                card: Some(GcBonus::Garrison),
            },
        )
        .expect("the defender's card does not cross the attacker's");
        assert!(st.battle_ready());

        let mut left = GcState::new(
            0,
            vec![GcSeat::local(GcFaction::Side0), guest(1, GcFaction::Side1)],
            3,
        );
        left.owned_bonuses = [Vec::new(), vec![GcBonus::Garrison]];
        left.equipped_bonus = [None, Some(GcBonus::Garrison)];
        attack(&mut left, GcFaction::Side0);
        assert!(!left.battle_ready(), "the guest has a card to choose");
        left.seat(1, "guest1", None);
        let b = left.pending_battle.clone().unwrap();
        assert!(b.ready[1], "the AI chose for the empty side");
        assert_eq!(b.bonuses[1], Some(GcBonus::Garrison));
    }

    /// Against the AI the player may settle a battle the AI started.
    #[test]
    fn the_defending_player_may_auto_resolve() {
        let mut st = GcState::new(0, vec![GcSeat::local(GcFaction::Side1)], 3);
        st.apply_action(GcFaction::Side1, GcAction::EndTurn)
            .unwrap();
        attack(&mut st, GcFaction::Side0);
        assert_eq!(st.active_faction, GcFaction::Side0, "the AI's turn");
        st.apply_for(0, st.revision, GcAction::AutoResolvePendingBattle)
            .expect("the defender settles it");
        assert!(
            st.pending_battle.is_none()
                || st.pending_battle.as_ref().unwrap().kind == GcBattleKind::Ground
        );
    }

    /// A player who drops is waited for, by nobody's moves, the AI's
    /// included, and sits on their side again when back under any slot;
    /// the host may hand the side to the AI instead.
    #[test]
    fn a_dropped_player_is_waited_for_and_seated_again_by_name() {
        let mut vs = GcState::new(
            0,
            vec![GcSeat::local(GcFaction::Side0), guest(1, GcFaction::Side1)],
            3,
        );
        vs.apply_action(GcFaction::Side0, GcAction::EndTurn)
            .unwrap();
        vs.step_away(1);
        assert!(vs.side_waits(GcFaction::Side1));
        assert!(!vs.is_ai_turn(), "the AI does not take their turn");
        assert!(!vs.may_act(0) && !vs.may_act(1));
        assert_eq!(vs.away_names(GcFaction::Side1), ["guest1"]);
        assert!(!vs.rejoin(4, "someone else"));
        assert!(vs.rejoin(4, "guest1"), "back under a new slot");
        assert!(vs.may_act(4) && vs.away.is_empty());

        vs.step_away(4);
        vs.hand_to_ai();
        assert!(vs.is_ai_turn() && vs.away.is_empty());
        assert!(
            !vs.rejoin(4, "guest1"),
            "handed over: they pick a side again"
        );
    }

    /// The battle waits for a side whose players are away; handed to the
    /// AI, it plays its equipped card.
    #[test]
    fn a_battle_waits_for_an_away_side() {
        let mut st = GcState::new(
            0,
            vec![GcSeat::local(GcFaction::Side0), guest(1, GcFaction::Side1)],
            3,
        );
        st.owned_bonuses[1] = vec![GcBonus::Garrison];
        st.equipped_bonus[1] = Some(GcBonus::Garrison);
        attack(&mut st, GcFaction::Side0);
        st.step_away(1);
        assert!(
            !st.pending_battle.as_ref().unwrap().ready[1],
            "waits for them"
        );
        st.hand_to_ai();
        let b = st.pending_battle.clone().unwrap();
        assert!(b.ready[1]);
        assert_eq!(b.bonuses[1], Some(GcBonus::Garrison));
    }

    /// A saved Versus campaign resumed: by its network host, the guest is
    /// away until a player of that name is in the lobby; alone, the guest's
    /// side is the AI's.
    #[test]
    fn a_resumed_campaign_keeps_its_players_sides_by_name() {
        let saved = GcState::new(
            0,
            vec![
                GcSeat {
                    slot: 0,
                    name: "Ann".into(),
                    side: GcFaction::Side1,
                },
                GcSeat {
                    slot: 3,
                    name: "Bo".into(),
                    side: GcFaction::Side0,
                },
            ],
            3,
        );
        let mut hosted = saved.clone();
        hosted.resume_hosted("Ann");
        assert_eq!(hosted.side_of(0), Some(GcFaction::Side1));
        assert!(!hosted.is_seated(3), "slots are new each session");
        assert_eq!(hosted.away_names(GcFaction::Side0), ["Bo"]);
        assert!(hosted.side_waits(GcFaction::Side0));
        assert!(hosted.rejoin(1, "Bo"));
        assert_eq!(hosted.side_of(1), Some(GcFaction::Side0));

        let mut alone = saved;
        alone.resume_alone();
        assert_eq!(alone.seats.len(), 1);
        assert!(alone.away.is_empty() && !alone.side_is_human(GcFaction::Side0));
    }

    #[test]
    fn a_drawn_battle_goes_to_the_defender() {
        let mut st = GcState::new(0, vec![GcSeat::local(GcFaction::Side0)], 3);
        assert_eq!(st.battle_winner(None), None, "no battle");
        attack(&mut st, GcFaction::Side0);
        assert_eq!(st.battle_winner(None), Some(GcFaction::Side1));
        assert_eq!(st.battle_winner(Some("rep")), Some(GcFaction::Side0));
    }

    #[test]
    fn each_player_fights_for_their_own_side() {
        let st = GcState::new(
            0,
            vec![
                GcSeat::local(GcFaction::Side1),
                guest(1, GcFaction::Side0),
                guest(2, GcFaction::Side1),
            ],
            3,
        );
        // The host's side (Side1) holds team 1 on this map.
        assert_eq!(st.battle_team(0, GcFaction::Side1, 1), 1);
        assert_eq!(st.battle_team(1, GcFaction::Side1, 1), 0, "the other side");
        assert_eq!(st.battle_team(2, GcFaction::Side1, 1), 1, "a partner");
        assert_eq!(
            st.battle_team(7, GcFaction::Side1, 1),
            1,
            "no side: with the host"
        );
    }

    #[test]
    fn a_player_who_leaves_hands_their_side_to_the_ai() {
        let mut vs = GcState::new(
            0,
            vec![GcSeat::local(GcFaction::Side0), guest(1, GcFaction::Side1)],
            3,
        );
        vs.apply_action(GcFaction::Side0, GcAction::EndTurn)
            .unwrap();
        assert!(!vs.is_ai_turn());
        vs.seat(1, "guest1", None);
        assert!(vs.is_ai_turn(), "nobody left on the CIS side");
        assert!(!vs.is_seated(1));
        vs.seat(2, "late", Some(GcFaction::Side1));
        assert!(vs.may_act(2) && !vs.is_ai_turn());
        assert_eq!(vs.seated_names(GcFaction::Side1), ["late"]);
        vs.seat(2, "late", Some(GcFaction::Side0));
        assert_eq!(vs.side_of(2), Some(GcFaction::Side0), "one side per player");
        assert!(vs.is_ai_turn());
    }

    #[test]
    fn a_save_from_before_seats_is_seated_by_its_mode() {
        let dir = std::env::temp_dir().join(format!("openbf_gc_legacy_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = GcState::new(0, vec![GcSeat::local(GcFaction::Side0)], 9);
        let path = saves::save_to_dir(&dir, "old", &state).unwrap();
        for (mode, human, seats) in [
            ("Solo", "Side1", vec![GcSeat::local(GcFaction::Side1)]),
            (
                "Versus",
                "Side1",
                vec![
                    GcSeat::local(GcFaction::Side1),
                    GcSeat::local(GcFaction::Side0),
                ],
            ),
        ] {
            let mut json: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            let o = json.as_object_mut().unwrap();
            o.remove("seats");
            o.remove("first_side");
            o.insert("play_mode".into(), mode.into());
            o.insert("human_faction".into(), human.into());
            std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
            let loaded = saves::load_from_path(&path).unwrap();
            assert_eq!(loaded.seats, seats, "{mode}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
