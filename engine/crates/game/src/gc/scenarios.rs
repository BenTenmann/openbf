//! BF2 Galactic Conquest planet graph, 3D coordinates (from `bf2_gal1`), and
//! the 4 classic era scenarios.

use super::{GcBonus, GcEra, GcFaction};

/// One planet node on the Galactic Conquest map.
#[derive(Clone, Copy, Debug)]
pub struct GcPlanetDef {
    /// Stem inside `bf2_gal1` (`<id>`, `<id>_camera`, `<id>_fleet1`, ...).
    pub id: &'static str,
    pub name: &'static str,
    /// Ground Conquest baked map key (matching `engine/missions/`).
    pub ground_map: &'static str,
    /// 3D world position from `bf2_gal1/manifest.ron`.
    pub pos_3d: [f32; 3],
    /// Per-turn credit income when controlled.
    pub income: u32,
    /// Thematic bonus associated with holding this world.
    pub signature_bonus: GcBonus,
}

/// All 15 playable BF2 Galactic Conquest worlds (all verified baked in BF2-only).
pub const PLANETS: &[GcPlanetDef] = &[
    GcPlanetDef {
        id: "cor",
        name: "Coruscant",
        ground_map: "bf2_cor1",
        pos_3d: [-0.04, -0.992, -57.028],
        income: 200,
        signature_bonus: GcBonus::Leader,
    },
    GcPlanetDef {
        id: "dea",
        name: "Death Star",
        ground_map: "bf2_dea1",
        pos_3d: [26.711, -0.409, -116.019],
        income: 150,
        signature_bonus: GcBonus::Sabotage,
    },
    GcPlanetDef {
        id: "myg",
        name: "Mygeeto",
        ground_map: "bf2_myg1",
        pos_3d: [76.0, 2.0, -90.0],
        income: 150,
        signature_bonus: GcBonus::EnhancedBlasters,
    },
    GcPlanetDef {
        id: "yav",
        name: "Yavin 4",
        ground_map: "bf2_yav1",
        pos_3d: [173.431, -8.957, -93.462],
        income: 150,
        signature_bonus: GcBonus::Reinforcements,
    },
    GcPlanetDef {
        id: "fel",
        name: "Felucia",
        ground_map: "bf2_fel1",
        pos_3d: [193.545, -11.207, -42.285],
        income: 120,
        signature_bonus: GcBonus::BactaTanks,
    },
    GcPlanetDef {
        id: "kas",
        name: "Kashyyyk",
        ground_map: "bf2_kas2",
        pos_3d: [132.0, 2.0, 5.0],
        income: 150,
        signature_bonus: GcBonus::Garrison,
    },
    GcPlanetDef {
        id: "kam",
        name: "Kamino",
        ground_map: "bf2_kam1",
        pos_3d: [161.196, -0.365, 63.402],
        income: 200,
        signature_bonus: GcBonus::Reinforcements,
    },
    GcPlanetDef {
        id: "tat",
        name: "Tatooine",
        ground_map: "tat2",
        pos_3d: [145.0, 4.0, 121.0],
        income: 120,
        signature_bonus: GcBonus::Supplies,
    },
    GcPlanetDef {
        id: "geo",
        name: "Geonosis",
        ground_map: "bf2_geo1",
        pos_3d: [80.0, 7.0, 134.0],
        income: 200,
        signature_bonus: GcBonus::AutoTurrets,
    },
    GcPlanetDef {
        id: "nab",
        name: "Naboo",
        ground_map: "bf2_nab2",
        pos_3d: [51.953, 0.708, 76.589],
        income: 150,
        signature_bonus: GcBonus::CombatShielding,
    },
    GcPlanetDef {
        id: "uta",
        name: "Utapau",
        ground_map: "bf2_uta1",
        pos_3d: [-60.0, 1.0, 127.0],
        income: 150,
        signature_bonus: GcBonus::EnergyBoost,
    },
    GcPlanetDef {
        id: "mus",
        name: "Mustafar",
        ground_map: "bf2_mus1",
        pos_3d: [-55.0, 2.0, 69.0],
        income: 150,
        signature_bonus: GcBonus::EnhancedBlasters,
    },
    GcPlanetDef {
        id: "dag",
        name: "Dagobah",
        ground_map: "bf2_dag1",
        pos_3d: [-0.455, 1.793, 102.715],
        income: 100,
        signature_bonus: GcBonus::Leader,
    },
    GcPlanetDef {
        id: "pol",
        name: "Polis Massa",
        ground_map: "bf2_pol1",
        pos_3d: [-129.01, -1.064, 92.805],
        income: 120,
        signature_bonus: GcBonus::BactaTanks,
    },
    GcPlanetDef {
        id: "hot",
        name: "Hoth",
        ground_map: "bf2_hot1",
        pos_3d: [-175.0, -10.0, 25.0],
        income: 200,
        signature_bonus: GcBonus::Garrison,
    },
    GcPlanetDef {
        id: "end",
        name: "Endor",
        ground_map: "bf2_end1",
        pos_3d: [-77.82, 11.0, -67.893],
        income: 150,
        signature_bonus: GcBonus::AutoTurrets,
    },
];

pub fn planet_by_id(id: &str) -> Option<&'static GcPlanetDef> {
    PLANETS.iter().find(|p| p.id == id)
}

/// The hyperspace lanes of each era, from each node to the nodes it reaches
/// (`ifs_freeform_init_cw` / `_gcw` `planetDestination` [V]). A node is a
/// planet or a deep-space waypoint (`starNN`, and the Civil War's `kam_star`
/// where Kamino stands in the Clone Wars): a fleet may stop on a waypoint,
/// and two fleets meeting there fight in space with no planet below.
pub const LANES_CW: &[(&str, &[&str])] = &[
    ("cor", &["star20", "myg", "star17"]),
    ("dag", &["star05", "star06", "nab"]),
    ("fel", &["star13", "yav"]),
    ("geo", &["star07", "tat"]),
    ("kas", &["star12", "star13", "star15", "star17"]),
    ("kam", &["star12", "star13", "tat"]),
    ("mus", &["star02", "star04", "star05"]),
    ("myg", &["star17", "cor", "star15"]),
    ("nab", &["star07", "star12", "star17", "dag"]),
    ("pol", &["star04", "star02"]),
    ("tat", &["geo", "kam"]),
    ("uta", &["star04", "star05", "star06"]),
    ("yav", &["star15", "fel"]),
    ("star02", &["mus", "star20", "pol"]),
    ("star04", &["mus", "pol", "uta"]),
    ("star05", &["mus", "uta", "dag"]),
    ("star06", &["uta", "dag", "star07"]),
    ("star07", &["nab", "geo", "star06"]),
    ("star12", &["kam", "nab", "kas"]),
    ("star13", &["kas", "kam", "fel"]),
    ("star15", &["kas", "yav", "myg"]),
    ("star17", &["cor", "myg", "kas", "nab"]),
    ("star20", &["star02", "cor"]),
];

pub const LANES_GCW: &[(&str, &[&str])] = &[
    ("cor", &["star20", "star18", "star17"]),
    ("dag", &["star05", "star06", "nab"]),
    ("end", &["star20", "star18"]),
    ("fel", &["star13", "yav"]),
    ("hot", &["star02", "star03"]),
    ("kas", &["star12", "star13", "star15", "star17"]),
    ("kam_star", &["tat", "star12", "star13"]),
    ("mus", &["star02", "star04", "star05"]),
    ("myg", &["star18", "star17", "star15"]),
    ("nab", &["star07", "star12", "star17", "dag"]),
    ("pol", &["star04", "star03"]),
    ("tat", &["star10", "kam_star"]),
    ("uta", &["star04", "star05", "star06"]),
    ("yav", &["star15", "fel"]),
    ("star02", &["hot", "mus"]),
    ("star03", &["hot", "pol"]),
    ("star04", &["mus", "pol", "uta"]),
    ("star05", &["mus", "uta", "dag"]),
    ("star06", &["uta", "dag", "star07"]),
    ("star07", &["nab", "star06", "star10"]),
    ("star10", &["star12", "tat", "star07"]),
    ("star12", &["star10", "kam_star", "nab", "kas"]),
    ("star13", &["kas", "kam_star", "fel"]),
    ("star15", &["kas", "yav", "myg"]),
    ("star17", &["cor", "kas", "myg", "nab"]),
    ("star18", &["cor", "myg", "end"]),
    ("star20", &["end", "cor"]),
];

/// `[ours]` A scenario planet the disc's map of that era has no node for
/// takes the waypoint at its place: Kamino the Civil War's `kam_star`, the
/// Death Star `star18` (the scene puts both at those points). replace: the
/// disc's own scenarios, which leave both planets out of the Civil War.
pub const STANDS_IN: [(&str, &str); 2] = [("kam_star", "kam"), ("star18", "dea")];

/// The space battles of an era: every fleet clash, over a planet or in deep
/// space, plays one picked at random (`spaceMission`, `SetLaunchMission`
/// main f11 [V]) - never another era's map, whose ships' turrets and
/// shield generators are the other sides' classes.
pub const DEEP_SPACE_MAPS_CW: [&str; 3] = ["bf2_spa3", "bf2_spa6", "bf2_spa7"];
pub const DEEP_SPACE_MAPS_GCW: [&str; 3] = ["bf2_spa1", "bf2_spa8", "bf2_spa9"];

pub fn lanes(era: GcEra) -> &'static [(&'static str, &'static [&'static str])] {
    match era {
        GcEra::CloneWars => LANES_CW,
        GcEra::GalacticCivilWar => LANES_GCW,
    }
}

pub fn deep_space_maps(era: GcEra) -> &'static [&'static str; 3] {
    match era {
        GcEra::CloneWars => &DEEP_SPACE_MAPS_CW,
        GcEra::GalacticCivilWar => &DEEP_SPACE_MAPS_GCW,
    }
}

/// Whether `id` names a deep-space waypoint rather than a planet.
pub fn is_waypoint(id: &str) -> bool {
    planet_by_id(id).is_none()
}

/// Which planets are included in a scenario and who owns them initially.
#[derive(Clone, Copy, Debug)]
pub struct GcScenarioDef {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub era: GcEra,
    pub starting_credits: [u32; 2],
    /// Planets owned by Side0 (Republic / Rebels) at start.
    pub side0_planets: &'static [&'static str],
    /// Planets owned by Side1 (CIS / Empire) at start.
    pub side1_planets: &'static [&'static str],
    /// Neutral planets in this campaign.
    pub neutral_planets: &'static [&'static str],
    /// Starting fleet planet IDs for Side0.
    pub side0_fleets: &'static [&'static str],
    /// Starting fleet planet IDs for Side1.
    pub side1_fleets: &'static [&'static str],
}

pub const SCENARIOS: &[GcScenarioDef] = &[
    GcScenarioDef {
        id: "cw_republic_strikes",
        title: "Republic Strikes Back",
        subtitle: "Clone Wars — Republic vs. Confederacy across the Outer Rim",
        era: GcEra::CloneWars,
        starting_credits: [1200, 1200],
        side0_planets: &["cor", "kam", "nab", "kas"],
        side1_planets: &["geo", "mus", "myg", "uta"],
        neutral_planets: &["fel", "tat", "pol", "dag", "yav"],
        side0_fleets: &["cor", "kam"],
        side1_fleets: &["geo", "myg"],
    },
    GcScenarioDef {
        id: "cw_dark_side",
        title: "Dark Side Rising",
        subtitle: "Clone Wars — Separatist fleets push toward the Core",
        era: GcEra::CloneWars,
        starting_credits: [1000, 1400],
        side0_planets: &["cor", "kam", "kas"],
        side1_planets: &["geo", "mus", "myg", "fel", "uta"],
        neutral_planets: &["nab", "tat", "pol", "dag", "yav"],
        side0_fleets: &["cor"],
        side1_fleets: &["geo", "fel"],
    },
    GcScenarioDef {
        id: "gcw_birth_rebellion",
        title: "Birth of the Rebellion",
        subtitle: "Galactic Civil War — Rebels rise from the Rim against the Empire",
        era: GcEra::GalacticCivilWar,
        starting_credits: [1200, 1200],
        side0_planets: &["yav", "hot", "dag", "pol"],
        side1_planets: &["cor", "dea", "end", "myg"],
        neutral_planets: &["tat", "nab", "kas", "fel", "mus", "uta", "kam"],
        side0_fleets: &["yav", "hot"],
        side1_fleets: &["cor", "dea"],
    },
    GcScenarioDef {
        id: "gcw_total_war",
        title: "Galactic Civil War",
        subtitle: "Galactic Civil War — Full-galaxy clash for every major system",
        era: GcEra::GalacticCivilWar,
        starting_credits: [1500, 1500],
        side0_planets: &["yav", "hot", "nab", "kas", "tat"],
        side1_planets: &["cor", "dea", "end", "myg", "mus"],
        neutral_planets: &["fel", "kam", "uta", "pol", "dag"],
        side0_fleets: &["yav", "hot"],
        side1_fleets: &["cor", "end"],
    },
];

impl GcScenarioDef {
    pub fn contains_planet(&self, id: &str) -> bool {
        self.side0_planets.contains(&id)
            || self.side1_planets.contains(&id)
            || self.neutral_planets.contains(&id)
    }

    pub fn starting_owner(&self, id: &str) -> Option<GcFaction> {
        if self.side0_planets.contains(&id) {
            Some(GcFaction::Side0)
        } else if self.side1_planets.contains(&id) {
            Some(GcFaction::Side1)
        } else {
            None
        }
    }
}
