//! 3D planet and galaxy renderer backed by `bf2_gal1`.
//!
//! - Campaign battle screen (`advance_and_build`): matches PS2 `ifs_campaign_battle`
//!   and `ifs_campaign_main` zoom-2 state (`<planet>_camera`, single spinning planet,
//!   galaxy mesh hidden).
//! - Galactic Conquest (`advance_and_build_galaxy`): the scene `ifs_freeform_main`
//!   keeps on screen (`ifs_freeform_main.luac`, function numbers are the chunk's
//!   prototypes) [V]:
//!   - the map camera looks at the selected planet (`SelectPlanet` f9:
//!     `MoveCameraToEntity`) from a per-level offset and pitch (`Enter` f40 pc
//!     281-299: level 0 at (0, 200, 480) pitched -0.05, level 1 at (0, 100, 150)
//!     pitched -0.025; level 2 from `ifs_freeform_init_common` f1's
//!     `cameraOffset`, (0, 1, 1) for every planet);
//!   - `UpdateZoom` (f20) fades `gal_prp_galaxy` and the `<planet>_system` rings
//!     out going into level 2 and back in leaving it (a half cosine over the
//!     transition), hides every planet globe and fleet model but the selected
//!     planet's, and shows those only at level 2 or while leaving it; Polis
//!     Massa and the Death Star have no system ring;
//!   - a fleet's model stands at `<planet>_fleet1` / `_fleet2` (`Setup` f39 pc
//!     149-177), team 1 (Republic / Rebels) at the first.
//!
//!   The planets, lanes and fleets at levels 0 and 1 are the overlay sprites
//!   (`ui::hud_draw::gc`), not models.

use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::path::Path;

use core::fmath::FloatExt;
use game::gc::scenarios::planet_by_id;
use game::gc::{GcFaction, GcState};
use glam::{Mat4, Vec3};
use render::{Camera, DrawCmd, DrawLayer, LightPath, ParticleDraw, PointLight, Renderer};

const PLANET_GLOBES: &[&str] = &[
    "geo",
    "myg",
    "cor",
    "fel",
    "kas",
    "uta",
    "nab",
    "mus",
    "kam",
    "dea",
    "pol",
    "tat",
    "yav",
    "yav_giant",
    "hot",
    "dag",
    "end",
    "end_giant",
];

const SHIP_CLASSES: &[&str] = &[
    "gal_prp_assaultship",
    "gal_prp_fedcruiser",
    "gal_prp_moncalamaricruiser",
    "gal_prp_stardestroyer",
];

const BONUS_MODELS: &[&str] = &[
    "gal_shell_adrenaline",
    "gal_shell_advanced_armor",
    "gal_shell_bacta_refinery",
    "gal_shell_blaster_amplification",
    "gal_shell_defense_grid",
    "gal_shell_espionage",
    "gal_shell_leadership",
    "gal_shell_reinforcements",
    "gal_shell_supply_cache",
    "gal_shell_empty",
];

/// `GAL1.LVL` `anmg` `rotate` / `tilt`: 0..2π over 120.0s, ±5° X-axis axial tilt.
const PLANET_SPIN_RAD_PER_SEC: f32 = TAU / 120.0;
const PLANET_AXIAL_TILT_RAD: f32 = 0.087_266_46;
/// `GAL1.LVL` `anmg` `gal_rotate`: 0..2π over 300.0s.
const GALAXY_SPIN_RAD_PER_SEC: f32 = TAU / 300.0;
/// `slot8` `eeMemory.bin` (`0x15ce370`): projection `Y_scale = 2.9299` -> `2 * atan(1/2.9299)`.
pub(super) const PS2_GAL_FOV_Y_RAD: f32 = 0.657_782_2;

/// The map camera's eye offset from the selected planet and its added pitch
/// per zoom level (module doc).
const CAMERA_OFFSET: [Vec3; 3] = [
    Vec3::new(0.0, 200.0, 480.0),
    Vec3::new(0.0, 100.0, 150.0),
    Vec3::new(0.0, 1.0, 1.0),
];
const CAMERA_PITCH: [f32; 3] = [-0.05, -0.025, 0.0];
/// PROVISIONAL `[ours]`: a zoom's seconds and how fast the camera follows a
/// new selection (the engine's map camera is not traced). measure: a PS2
/// capture of L2 / R2 and of a planet change on the galaxy screen.
const ZOOM_SECONDS: f32 = 1.0;
const PAN_RATE: f32 = 6.0;
/// Planets without a `_system` ring (`UpdateZoom` f20 pc 84-87).
const NO_SYSTEM: [&str; 2] = ["pol", "dea"];

/// The Bonus screen's card ring in the camera's frame (`-Z` ahead),
/// `ifs_freeform_purchase_tech` [V] (main pc 0-37, f8, f27): each card on a
/// circle centred 55 ahead and 2 down, at angle `a` from straight ahead
/// (x = r·sin a, z = -55 + r·cos a), faded to 0.125 + 0.825·cos²a in front
/// and 0.125 behind, turned by the quaternion (√½·cos h, √½·cos h, √½·sin h,
/// −√½·sin h) with h = (a + spin) / 2; the equipped card 4.5 up and 35 ahead
/// at x = −11.5 + 5.75 per slot, square to the camera.
const CARD_Y: f32 = -2.0;
const CARD_Z: f32 = -55.0;
const USE_Y: f32 = 4.5;
const USE_Z: f32 = -35.0;
const USE_X: f32 = -2.0 * 5.75;
const USE_SPACING: f32 = 5.75;

/// The purchase screens' interface light set (`ifs_freeform_purchase` main
/// pc 0-27 [V], `ScriptCB_SetIFaceLighting`): an ambient of 0.25 and one
/// white light travelling (0, -0.7, -0.7) in the camera's frame.
pub(in super::super) const PURCHASE_LIGHT: (f32, [f32; 3]) = (
    0.25,
    [
        0.0,
        -std::f32::consts::FRAC_1_SQRT_2,
        -std::f32::consts::FRAC_1_SQRT_2,
    ],
);

/// One card of the ring this frame.
#[derive(Clone, Copy, Debug)]
pub(in super::super) struct CarouselCard {
    pub model: &'static str,
    /// Its angle from straight ahead.
    pub a: f32,
    pub radius: f32,
    pub spin: f32,
}

/// The ring and the equipped card's mesh (`gal_shell_empty` for none).
#[derive(Clone, Debug, Default)]
pub(in super::super) struct Carousel {
    pub cards: Vec<CarouselCard>,
    pub using: Vec<&'static str>,
}

/// A card's place and turn in the camera's frame, and its alpha (f8).
pub(in super::super) fn card_pose(c: &CarouselCard) -> (Vec3, glam::Quat, f32) {
    let (s, co) = c.a.sin_cos();
    let at = Vec3::new(c.radius * s, CARD_Y, CARD_Z + c.radius * co);
    let alpha = if co > 0.0 {
        0.125 + 0.825 * co * co
    } else {
        0.125
    };
    let h = 0.5 * (c.a + c.spin);
    let k = std::f32::consts::FRAC_1_SQRT_2;
    let (sh, ch) = h.sin_cos();
    (
        at,
        glam::Quat::from_xyzw(k * ch, k * sh, -k * sh, k * ch),
        alpha,
    )
}

/// The equipped card's place in the camera's frame (f27).
pub(in super::super) fn use_pose(slot: usize) -> (Vec3, glam::Quat) {
    let k = std::f32::consts::FRAC_1_SQRT_2;
    let x = USE_X + USE_SPACING * (slot + 1) as f32;
    (
        Vec3::new(x, USE_Y, USE_Z),
        glam::Quat::from_xyzw(k, 0.0, 0.0, k),
    )
}

/// The map camera's level (`SetMapCameraZoom` 0 / 1 / 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum GcZoom {
    /// Level 0: the galaxy.
    Overview,
    /// Level 1: closer in on the selected planet.
    Sector,
    /// Level 2: the selected planet's globe (`ifs_freeform_focus`, battles).
    Planet,
}

impl GcZoom {
    fn level(self) -> usize {
        match self {
            GcZoom::Overview => 0,
            GcZoom::Sector => 1,
            GcZoom::Planet => 2,
        }
    }
}

/// The map camera: its level, the level it leaves and how far through, and
/// the planet it follows.
#[derive(Clone, Debug)]
pub(in super::super) struct GcCameraRig {
    pub zoom: GcZoom,
    from: GcZoom,
    /// 0 → 1 through the current zoom.
    t: f32,
    target: Vec3,
    initialized: bool,
}

impl Default for GcCameraRig {
    fn default() -> Self {
        Self {
            zoom: GcZoom::Overview,
            from: GcZoom::Overview,
            t: 1.0,
            target: Vec3::ZERO,
            initialized: false,
        }
    }
}

impl GcCameraRig {
    pub fn set_zoom(&mut self, zoom: GcZoom) {
        if zoom != self.zoom {
            self.from = self.zoom;
            self.zoom = zoom;
            self.t = 0.0;
        }
    }

    /// One level in (R2, the wheel forward).
    pub fn zoom_in(&mut self) {
        self.set_zoom(match self.zoom {
            GcZoom::Overview => GcZoom::Sector,
            _ => GcZoom::Planet,
        });
    }

    /// One level out (L2, the wheel back).
    pub fn zoom_out(&mut self) {
        self.set_zoom(match self.zoom {
            GcZoom::Planet => GcZoom::Sector,
            _ => GcZoom::Overview,
        });
    }

    /// `UpdateZoom`'s `renderAlpha` (f20 pc 0-37): 1 away from level 2, a
    /// half cosine down going in, up coming out, 0 at level 2.
    pub fn render_alpha(&self) -> f32 {
        let settled = self.t >= 1.0;
        if self.zoom == GcZoom::Planet {
            if settled {
                0.0
            } else {
                0.5 + 0.5 * (PI * self.t).cos()
            }
        } else if self.from == GcZoom::Planet && !settled {
            0.5 - 0.5 * (PI * self.t).cos()
        } else {
            1.0
        }
    }

    /// Whether the current zoom has finished.
    pub fn settled(&self) -> bool {
        self.t >= 1.0
    }

    /// Whether the selected planet's globe and fleets show (f20 pc 59-68).
    pub fn close_up(&self) -> bool {
        self.zoom == GcZoom::Planet || (self.from == GcZoom::Planet && self.t < 1.0)
    }

    fn advance(&mut self, goal: Vec3, dt: f32) {
        if self.initialized {
            let a = 1.0 - (-PAN_RATE * dt.clamp(0.0, 0.1)).exp();
            self.target = self.target.lerp(goal, a);
        } else {
            self.target = goal;
            self.initialized = true;
        }
        self.t = (self.t + dt / ZOOM_SECONDS).fmin(1.0);
    }

    /// The eye this frame: between the two levels' offsets (eased, their
    /// lengths blended geometrically so the dive is even), looking at the
    /// followed planet, with the levels' pitch added.
    pub fn camera(&self) -> Camera {
        let s = 0.5 - 0.5 * (PI * self.t.clamp(0.0, 1.0)).cos();
        let (a, b) = (self.from.level(), self.zoom.level());
        let (oa, ob) = (CAMERA_OFFSET[a], CAMERA_OFFSET[b]);
        let len = (oa.length().ln() * (1.0 - s) + ob.length().ln() * s).exp();
        let dir = oa.normalize().lerp(ob.normalize(), s).normalize_or(Vec3::Z);
        let offset = dir * len;
        let near = (len * 0.01).clamp(0.02, 1.0);
        let mut cam = camera_look_at(
            self.target + offset,
            self.target,
            PS2_GAL_FOV_Y_RAD,
            near,
            2500.0,
        );
        cam.pitch += CAMERA_PITCH[a] * (1.0 - s) + CAMERA_PITCH[b] * s;
        cam
    }
}

struct PlanetGroup {
    center: Vec3,
    draws: Vec<(usize, Mat4)>,
}

struct GalaxyStars {
    pivot: Vec3,
    base_matrix: Mat4,
    effects: Vec<manifest::ManifestAttachedEffect>,
}

/// Uploaded `bf2_gal1` scene: the galaxy, the planet globes and their
/// system rings, the four capital ships and nine bonus cards as templates,
/// the per-planet cameras, lights, entity matrices and fleet anchors, and
/// the galaxy's glow stars.
pub(super) struct GalPlanetView {
    gpu: game::viewer::SceneGpu,
    planets: HashMap<String, PlanetGroup>,
    /// Each planet's and deep-space waypoint's entity matrix
    /// (`GetEntityMatrix`), by name.
    planet_mats: HashMap<String, Mat4>,
    /// `<planet>_fleet1` / `_fleet2` (team 1, team 2).
    fleet_slots: HashMap<String, [Option<Mat4>; 2]>,
    systems: HashMap<String, PlanetGroup>,
    galaxy_mesh: Option<PlanetGroup>,
    ships: HashMap<String, Vec<(usize, Mat4)>>,
    bonus_cards: HashMap<String, Vec<(usize, Mat4)>>,
    cameras: HashMap<String, Camera>,
    lights: HashMap<String, Vec<PointLight>>,
    galaxy: Option<GalaxyStars>,
    fx_lib: game::fx::Library,
    spin_angle: f32,
    galaxy_angle: f32,
    orbit_time: f32,
}

fn planet_anim(name: &str) -> (f32, f32) {
    match name {
        // `GAL1.LVL` `anmg` `tilt`: `rhn`, `yav`, `nab`, `bes`
        "yav" | "nab" => (-PLANET_AXIAL_TILT_RAD, PLANET_SPIN_RAD_PER_SEC),
        // `gal_prp_death_star` has no rotation animation in `GAL1.LVL`.
        "dea" => (0.0, 0.0),
        // `GAL1.LVL` `anmg` `rotate`: all other campaign globes + `yav_giant`.
        _ => (PLANET_AXIAL_TILT_RAD, PLANET_SPIN_RAD_PER_SEC),
    }
}

/// Converts a PS2 `gal_prp_camera_pos` instance (`+Z` forward, `+Y` up, `-X` right)
/// into a [`render::Camera`] (`-Z` forward).
fn camera_from_instance(rotation: [[f32; 3]; 3], translation: [f32; 3]) -> Camera {
    let right = -Vec3::from(rotation[0]).normalize_or(Vec3::X);
    let fwd = Vec3::from(rotation[2]).normalize_or(Vec3::NEG_Z);
    let pitch = fwd.y.clamp(-1.0, 1.0).asin();
    let yaw = (-fwd.x).atan2(-fwd.z);
    let (sy, cy) = yaw.sin_cos();
    let right0 = Vec3::new(cy, 0.0, -sy);
    let up0 = right0.cross(fwd);
    let roll = (-right.dot(up0)).atan2(right.dot(right0));
    Camera {
        position: Vec3::from(translation),
        yaw,
        pitch,
        roll,
        fov_y: PS2_GAL_FOV_Y_RAD,
        near: 0.1,
        far: 2500.0,
    }
}

/// Build a [`Camera`] at `pos` looking at `target` (Y-up, zero roll).
fn camera_look_at(pos: Vec3, target: Vec3, fov_y: f32, near: f32, far: f32) -> Camera {
    let fwd = (target - pos).normalize_or(Vec3::NEG_Z);
    let pitch = fwd.y.clamp(-0.999, 0.999).asin();
    let yaw = (-fwd.x).atan2(-fwd.z);
    Camera {
        position: pos,
        yaw,
        pitch,
        roll: 0.0,
        fov_y,
        near,
        far,
    }
}

fn identity_rot() -> [[f32; 3]; 3] {
    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
}

impl GalPlanetView {
    pub(super) fn load(assets_dir: &Path, r: &mut Renderer) -> Option<Self> {
        let dir = assets_dir.join("bf2_gal1");
        let mut scene = match game::assets::load_scene(&dir) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("campaign planet scene load failed: {e:#}");
                return None;
            }
        };

        let mut cameras = HashMap::new();
        let mut galaxy_inst = None;
        for inst in &scene.manifest.instances {
            let lower = inst.name.to_ascii_lowercase();
            if let Some(stem) = lower.strip_suffix("_camera") {
                cameras.insert(
                    stem.to_owned(),
                    camera_from_instance(inst.rotation, inst.translation),
                );
            } else if lower == "gal_prp_galaxy" {
                galaxy_inst = Some((
                    Vec3::from(inst.translation),
                    game::viewer::instance_matrix(inst.rotation, inst.translation),
                ));
            }
        }

        let galaxy_effects = scene
            .resolve_class("gal_prp_galaxy")
            .map(|c| c.effects.clone())
            .unwrap_or_default();
        let galaxy =
            galaxy_inst
                .filter(|_| !galaxy_effects.is_empty())
                .map(|(pivot, base_matrix)| GalaxyStars {
                    pivot,
                    base_matrix,
                    effects: galaxy_effects,
                });
        let fx_lib = game::fx::Library::load(assets_dir, &dir, "bf2", &[]);

        let mut lights: HashMap<String, Vec<PointLight>> = HashMap::new();
        let authored = game::point_light::authored(&scene.manifest);
        for (raw, light) in scene.manifest.point_lights.iter().zip(authored) {
            let lower = raw.name.to_ascii_lowercase();
            if let Some(stem) = lower
                .strip_suffix("_star")
                .or_else(|| lower.strip_suffix("_amb"))
            {
                lights.entry(stem.to_owned()).or_default().push(light);
            }
        }

        let mut planet_mats = HashMap::new();
        let mut fleet_slots: HashMap<String, [Option<Mat4>; 2]> = HashMap::new();
        for inst in &scene.manifest.instances {
            let lower = inst.name.to_ascii_lowercase();
            let m = game::viewer::instance_matrix(inst.rotation, inst.translation);
            let waypoint = lower == "kam_star"
                || lower
                    .strip_prefix("star")
                    .is_some_and(|n| n.len() == 2 && n.bytes().all(|b| b.is_ascii_digit()));
            if PLANET_GLOBES.contains(&lower.as_str()) || waypoint {
                planet_mats.insert(lower, m);
            } else if let Some(stem) = lower.strip_suffix("_fleet1") {
                fleet_slots.entry(stem.to_owned()).or_default()[0] = Some(m);
            } else if let Some(stem) = lower.strip_suffix("_fleet2") {
                fleet_slots.entry(stem.to_owned()).or_default()[1] = Some(m);
            }
        }

        // Keep planets, `gal_prp_galaxy`, and `<planet>_system` wireframe rings.
        scene.manifest.instances.retain(|inst| {
            if inst.class.eq_ignore_ascii_case("gal_prp_camera_pos") {
                return false;
            }
            let lower = inst.name.to_ascii_lowercase();
            PLANET_GLOBES.contains(&lower.as_str())
                || lower == "gal_prp_galaxy"
                || lower.ends_with("_system")
        });

        // Add one origin-centered template instance for each of the 4 capital ship classes.
        for &ship_cls in SHIP_CLASSES {
            if scene.resolve_class(ship_cls).is_some() {
                scene.manifest.instances.push(manifest::ManifestInstance {
                    class: ship_cls.to_owned(),
                    name: format!("__ship_{ship_cls}"),
                    rotation: identity_rot(),
                    translation: [0.0, 0.0, 0.0],
                    props: Vec::new(),
                });
            }
        }

        // Add synthetic class + geometry + origin instance for each 3D bonus card mesh.
        for &card_model in BONUS_MODELS {
            if !scene.manifest.models.iter().any(|m| m == card_model) {
                continue;
            }
            if !scene
                .manifest
                .geometries
                .iter()
                .any(|g| g.name.eq_ignore_ascii_case(card_model))
            {
                scene.manifest.geometries.push(manifest::ManifestGeometry {
                    name: card_model.to_owned(),
                    model: card_model.to_owned(),
                    lods: vec![("LOD0".to_owned(), card_model.to_owned())],
                    far: None,
                    hardpoints: Vec::new(),
                });
            }
            if scene.resolve_class(card_model).is_none() {
                scene.manifest.classes.push(manifest::ManifestClass {
                    name: card_model.to_owned(),
                    base: "prop".to_owned(),
                    geometry: Some(card_model.to_owned()),
                    collision: Vec::new(),
                    door: None,
                    hardpoints: Vec::new(),
                    attach: Vec::new(),
                    build_zone: None,
                    lights: Vec::new(),
                    effects: Vec::new(),
                    turret_rig: None,
                });
            }
            scene.manifest.instances.push(manifest::ManifestInstance {
                class: card_model.to_owned(),
                name: format!("__card_{card_model}"),
                rotation: identity_rot(),
                translation: [0.0, 0.0, 0.0],
                props: Vec::new(),
            });
        }

        let gpu = match game::viewer::upload_scene(r, &scene) {
            Ok(gpu) => gpu,
            Err(e) => {
                eprintln!("campaign planet scene upload failed: {e:#}");
                return None;
            }
        };

        let mut planets: HashMap<String, PlanetGroup> = HashMap::new();
        let mut systems: HashMap<String, PlanetGroup> = HashMap::new();
        let mut galaxy_mesh: Option<PlanetGroup> = None;
        let mut ships: HashMap<String, Vec<(usize, Mat4)>> = HashMap::new();
        let mut bonus_cards: HashMap<String, Vec<(usize, Mat4)>> = HashMap::new();

        for &(inst_idx, ref range) in &gpu.instance_draws {
            let Some(inst) = scene.manifest.instances.get(inst_idx as usize) else {
                continue;
            };
            let key = inst.name.to_ascii_lowercase();
            let center = Vec3::from(inst.translation);
            let mut entries = Vec::new();
            for draw_idx in range.clone() {
                if let Some(cmd) = gpu.draws.get(draw_idx) {
                    entries.push((draw_idx, cmd.model));
                }
            }
            if let Some(ship_cls) = key.strip_prefix("__ship_") {
                ships.insert(ship_cls.to_owned(), entries);
            } else if let Some(card_cls) = key.strip_prefix("__card_") {
                bonus_cards.insert(card_cls.to_owned(), entries);
            } else if key == "gal_prp_galaxy" {
                galaxy_mesh = Some(PlanetGroup {
                    center,
                    draws: entries,
                });
            } else if let Some(stem) = key.strip_suffix("_system") {
                systems.insert(
                    stem.to_owned(),
                    PlanetGroup {
                        center,
                        draws: entries,
                    },
                );
            } else {
                let group = planets.entry(key).or_insert_with(|| PlanetGroup {
                    center,
                    draws: Vec::new(),
                });
                group.draws.extend(entries);
            }
        }

        Some(Self {
            gpu,
            planets,
            planet_mats,
            fleet_slots,
            systems,
            galaxy_mesh,
            ships,
            bonus_cards,
            cameras,
            lights,
            galaxy,
            fx_lib,
            spin_angle: 0.0,
            galaxy_angle: 0.0,
            orbit_time: 0.0,
        })
    }

    /// Single-planet close-up frame for *Rise of the Empire* campaign battle screen.
    pub(super) fn advance_and_build(
        &mut self,
        planet: &str,
        dt: f32,
    ) -> (Camera, Vec<DrawCmd>, Vec<PointLight>, Vec<ParticleDraw>) {
        self.spin_angle = (self.spin_angle + dt * PLANET_SPIN_RAD_PER_SEC).rem_euclid(TAU);
        self.galaxy_angle = (self.galaxy_angle + dt * GALAXY_SPIN_RAD_PER_SEC).rem_euclid(TAU);
        let key = planet.to_ascii_lowercase();
        let mut draws = Vec::new();
        let mut push_group = |name: &str| {
            let Some(group) = self.planets.get(name) else {
                return;
            };
            let (tilt, spin_rate) = planet_anim(name);
            let spin = if spin_rate == 0.0 && tilt == 0.0 {
                Mat4::IDENTITY
            } else {
                let angle = if spin_rate == 0.0 {
                    0.0
                } else {
                    self.spin_angle
                };
                Mat4::from_translation(group.center)
                    * Mat4::from_rotation_x(tilt)
                    * Mat4::from_rotation_y(angle)
                    * Mat4::from_translation(-group.center)
            };
            for &(idx, base_model) in &group.draws {
                let mut cmd = self.gpu.draws[idx];
                cmd.model = spin * base_model;
                cmd.cull = None;
                cmd.lod = None;
                draws.push(cmd);
            }
        };
        push_group(&key);
        if key == "yav" {
            push_group("yav_giant");
        } else if key == "end" {
            push_group("end_giant");
        }

        let camera = self.cameras.get(&key).copied().unwrap_or_default();
        let lights = self.lights.get(&key).cloned().unwrap_or_default();
        let particles = self
            .galaxy
            .as_ref()
            .map(|gal| {
                let gal_spin = Mat4::from_translation(gal.pivot)
                    * Mat4::from_rotation_y(self.galaxy_angle)
                    * Mat4::from_translation(-gal.pivot);
                let gal_matrix = gal_spin * gal.base_matrix;
                gal.effects
                    .iter()
                    .filter_map(|eff| game::fx::prop_glow_draw(&self.fx_lib, gal_matrix, eff, None))
                    .collect()
            })
            .unwrap_or_default();
        (camera, draws, lights, particles)
    }

    /// Every planet entity's matrix by stem (the overlay's anchors).
    pub(super) fn planet_matrices(&self) -> HashMap<String, Mat4> {
        self.planet_mats.clone()
    }

    /// One Galactic Conquest frame (module doc): the camera following
    /// `focus`, the galaxy and system rings faded by the zoom, the focused
    /// planet's globe and fleets at level 2, and the Bonus screen's ring;
    /// `dim` darkens the galaxy under it (its 0.75 black veil, f31).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn advance_and_build_galaxy(
        &mut self,
        state: &GcState,
        rig: &mut GcCameraRig,
        focus: &str,
        carousel: Option<&Carousel>,
        dim: f32,
        entity_cam: bool,
        dt: f32,
    ) -> (Camera, Vec<DrawCmd>, Vec<PointLight>, Vec<ParticleDraw>) {
        self.spin_angle = (self.spin_angle + dt * PLANET_SPIN_RAD_PER_SEC).rem_euclid(TAU);
        self.galaxy_angle = (self.galaxy_angle + dt * GALAXY_SPIN_RAD_PER_SEC).rem_euclid(TAU);
        self.orbit_time += dt;

        let goal = self
            .planet_mats
            .get(focus)
            .map(|m| m.w_axis.truncate())
            .or_else(|| planet_by_id(focus).map(|p| Vec3::from(p.pos_3d)))
            .unwrap_or(Vec3::ZERO);
        rig.advance(goal, dt);
        // A battle moves the camera onto the planet's `<planet>_camera`
        // (`ifs_freeform_battle` f0: `MoveCameraToEntity(planet .. "_camera")`),
        // the pose the campaign's planet screen uses.
        let camera = match self.cameras.get(focus) {
            Some(c) if entity_cam && rig.zoom == GcZoom::Planet && rig.settled() => *c,
            _ => rig.camera(),
        };
        let alpha = rig.render_alpha();
        let close_up = rig.close_up();

        let mut draws = Vec::new();
        let fade = [alpha * dim, alpha * dim, alpha * dim, alpha];
        if alpha > 0.0 {
            if let (Some(gal), Some(stars)) = (&self.galaxy_mesh, &self.galaxy) {
                let spin = Mat4::from_translation(stars.pivot)
                    * Mat4::from_rotation_y(self.galaxy_angle)
                    * Mat4::from_translation(-stars.pivot);
                for &(idx, base_model) in &gal.draws {
                    let mut cmd = self.gpu.draws[idx];
                    cmd.model = spin * base_model;
                    cmd.color = fade;
                    cmd.cull = None;
                    cmd.lod = None;
                    draws.push(cmd);
                }
            }
            for pdef in state.active_planets() {
                if NO_SYSTEM.contains(&pdef.id) {
                    continue;
                }
                let Some(sys) = self.systems.get(pdef.id) else {
                    continue;
                };
                for &(idx, base_model) in &sys.draws {
                    let mut cmd = self.gpu.draws[idx];
                    cmd.model = base_model;
                    cmd.color = fade;
                    cmd.cull = None;
                    cmd.lod = None;
                    draws.push(cmd);
                }
            }
        }

        if close_up {
            let mut push_globe = |name: &str| {
                let Some(group) = self.planets.get(name) else {
                    return;
                };
                let (tilt, spin_rate) = planet_anim(name);
                let angle = if spin_rate == 0.0 {
                    0.0
                } else {
                    self.spin_angle
                };
                let spin = Mat4::from_translation(group.center)
                    * Mat4::from_rotation_x(tilt)
                    * Mat4::from_rotation_y(angle)
                    * Mat4::from_translation(-group.center);
                for &(idx, base_model) in &group.draws {
                    let mut cmd = self.gpu.draws[idx];
                    cmd.model = spin * base_model;
                    cmd.cull = None;
                    cmd.lod = None;
                    draws.push(cmd);
                }
            };
            push_globe(focus);
            match focus {
                "yav" => push_globe("yav_giant"),
                "end" => push_globe("end_giant"),
                _ => {}
            }
            let slots = self.fleet_slots.get(focus).copied().unwrap_or_default();
            for fleet in state.fleets.iter().filter(|f| f.planet == focus) {
                let slot = usize::from(fleet.owner == GcFaction::Side1);
                let (Some(at), Some(ship)) = (
                    slots[slot],
                    self.ships.get(fleet.owner.ship_model(state.era)),
                ) else {
                    continue;
                };
                for &(idx, base_model) in ship {
                    let mut cmd = self.gpu.draws[idx];
                    cmd.model = at * base_model;
                    cmd.cull = None;
                    cmd.lod = None;
                    draws.push(cmd);
                }
            }
        }

        if let Some(ring) = carousel {
            let fwd = camera.forward();
            let right = camera.right();
            let up = right.cross(fwd);
            // Interface draws are placed relative to the eye (`LightPath::Iface`).
            let frame = Mat4::from_cols(
                right.extend(0.0),
                up.extend(0.0),
                (-fwd).extend(0.0),
                glam::Vec4::W,
            );
            let mut push_card = |model: &str, at: Vec3, turn: glam::Quat, alpha: f32| {
                let Some(card_draws) = self.bonus_cards.get(model) else {
                    return;
                };
                let m = frame * Mat4::from_rotation_translation(turn, at);
                for &(idx, base_model) in card_draws {
                    let mut cmd = self.gpu.draws[idx];
                    cmd.model = m * base_model;
                    // A UI model, lit by the interface light set: the
                    // purchase screen's own (`PURCHASE_LIGHT`).
                    cmd.light = LightPath::Iface;
                    cmd.layer = DrawLayer::Blend;
                    cmd.additive = false;
                    cmd.color = [1.0, 1.0, 1.0, alpha];
                    cmd.cull = None;
                    cmd.lod = None;
                    draws.push(cmd);
                }
            };
            for c in &ring.cards {
                let (at, turn, alpha) = card_pose(c);
                push_card(c.model, at, turn, alpha);
            }
            for (slot, model) in ring.using.iter().enumerate() {
                let (at, turn) = use_pose(slot);
                push_card(model, at, turn, 1.0);
            }
        }

        let lights = if close_up {
            self.lights.get(focus).cloned().unwrap_or_default()
        } else {
            Vec::new()
        };
        let particles = match (&self.galaxy, alpha > 0.0) {
            (Some(gal), true) => {
                let spin = Mat4::from_translation(gal.pivot)
                    * Mat4::from_rotation_y(self.galaxy_angle)
                    * Mat4::from_translation(-gal.pivot);
                let gal_matrix = spin * gal.base_matrix;
                gal.effects
                    .iter()
                    .filter_map(|eff| game::fx::prop_glow_draw(&self.fx_lib, gal_matrix, eff, None))
                    .map(|mut p| {
                        p.color = p.color.map(|c| (f32::from(c) * dim) as u8);
                        p
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        (camera, draws, lights, particles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overview_camera_sits_at_the_level_0_offset() {
        let mut rig = GcCameraRig::default();
        let planet = Vec3::new(10.0, -1.0, -57.0);
        rig.advance(planet, 0.016);
        let cam = rig.camera();
        assert!(cam
            .position
            .abs_diff_eq(planet + Vec3::new(0.0, 200.0, 480.0), 1e-3));
        // Looking at the planet, then 0.05 rad further down.
        let look = (200.0_f32 / 480.0).atan();
        assert!(
            (cam.pitch + look + 0.05).abs() < 1e-4,
            "pitch {}",
            cam.pitch
        );
        assert_eq!(rig.render_alpha(), 1.0);
        assert!(!rig.close_up());
    }

    #[test]
    fn the_selected_card_stands_out_front_facing_the_camera() {
        let front = CarouselCard {
            model: "gal_shell_empty",
            a: 0.0,
            radius: 29.0,
            spin: 0.0,
        };
        let (at, turn, alpha) = card_pose(&front);
        assert!(at.abs_diff_eq(Vec3::new(0.0, -2.0, -26.0), 1e-4));
        assert!((alpha - 0.95).abs() < 1e-5);
        // Face up it turns as the equipped card does (f27's quaternion).
        assert!(turn.abs_diff_eq(use_pose(0).1, 1e-6));
        let behind = CarouselCard { a: 2.0, ..front };
        assert_eq!(card_pose(&behind).2, 0.125);
    }

    #[test]
    fn zooming_to_the_planet_fades_the_map_out_and_back() {
        let mut rig = GcCameraRig::default();
        rig.advance(Vec3::ZERO, 0.0);
        rig.set_zoom(GcZoom::Planet);
        assert!(rig.close_up());
        assert_eq!(rig.render_alpha(), 1.0);
        rig.advance(Vec3::ZERO, ZOOM_SECONDS * 0.5);
        assert!((rig.render_alpha() - 0.5).abs() < 1e-4);
        rig.advance(Vec3::ZERO, ZOOM_SECONDS);
        assert_eq!(rig.render_alpha(), 0.0);
        let cam = rig.camera();
        assert!(cam.position.abs_diff_eq(Vec3::new(0.0, 1.0, 1.0), 1e-4));
        rig.zoom_out();
        assert_eq!(rig.zoom, GcZoom::Sector);
        assert!(rig.close_up(), "the globe stays while leaving level 2");
        assert_eq!(rig.render_alpha(), 0.0);
        rig.advance(Vec3::ZERO, ZOOM_SECONDS);
        assert!(!rig.close_up());
        assert_eq!(rig.render_alpha(), 1.0);
    }

    #[test]
    fn myg_camera_basis_matches_ps2_slot8() {
        let cam = camera_from_instance(
            [
                [0.33887953, -0.000043987424, 0.94082975],
                [-0.1920871, 0.9789327, 0.06923405],
                [-0.92101204, -0.20418328, 0.3317318],
            ],
            [76.995, 2.201, -90.337],
        );
        let fwd = cam.forward();
        let right = cam.right();
        let up = right.cross(fwd);
        assert!(fwd.abs_diff_eq(Vec3::new(-0.921012, -0.204183, 0.331732), 1e-4));
        assert!(right.abs_diff_eq(Vec3::new(-0.338871, 0.0, -0.940833), 1e-4));
        assert!(up.abs_diff_eq(Vec3::new(-0.192102, 0.978933, 0.069192), 1e-4));
    }

    #[test]
    #[ignore = "requires GPU adapter and baked bf2_gal1"]
    fn gal1_renders_the_galaxy_overview() {
        let root = game::assets::baked_root();
        let mut r = Renderer::new_headless(1280, 720).expect("headless GPU");
        let mut gal = GalPlanetView::load(&root, &mut r).expect("bf2_gal1 loads");
        assert!(gal.galaxy_mesh.is_some(), "gal_prp_galaxy mesh must load");
        assert_eq!(gal.ships.len(), 4, "all 4 capital ship meshes must load");

        let state = GcState::new(
            0,
            vec![game::gc::GcSeat::local(game::gc::GcFaction::Side0)],
            42,
        );
        let mut rig = GcCameraRig::default();
        (r.time, r.water_time) = render::advance_clocks(r.time, r.water_time, 0.1);
        let (cam, draws, lights, particles) =
            gal.advance_and_build_galaxy(&state, &mut rig, "cor", None, 1.0, false, 0.1);
        assert!(
            !draws.is_empty(),
            "expected the galaxy and the system rings"
        );
        r.set_point_lights(lights);
        r.set_particles(particles);
        r.render(&cam, &draws, [0.0, 0.0, 0.0, 1.0])
            .expect("render");
        let rgba = r.capture_rgba().expect("capture").0;
        if let Some(out) = std::env::var_os("OPENBF_GAL_PREVIEW_PNG") {
            let png = render::encode_png_rgb(&rgba, 1280, 720).expect("encode png");
            std::fs::write(out, png).expect("write png");
        }
        let lit = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > 20 || px[1] > 20 || px[2] > 20)
            .count();
        assert!(lit > 40_000, "galaxy overview only lit {lit} pixels");
    }

    #[test]
    #[ignore = "requires GPU adapter and baked bf2_gal1"]
    fn gal1_renders_all_campaign_planets_centered_and_spinning() {
        let root = game::assets::baked_root();
        let mut r = Renderer::new_headless(640, 480).expect("headless GPU");
        let mut gal = GalPlanetView::load(&root, &mut r).expect("bf2_gal1 loads");

        let mut render_planet = |planet: &str, dt: f32| -> Vec<u8> {
            (r.time, r.water_time) = render::advance_clocks(r.time, r.water_time, dt);
            let (cam, draws, lights, particles) = gal.advance_and_build(planet, dt);
            assert!(!draws.is_empty(), "missing draws for planet {planet}");
            r.set_point_lights(lights);
            r.set_particles(particles);
            r.render(&cam, &draws, [0.0, 0.0, 0.0, 1.0])
                .expect("render");
            r.capture_rgba().expect("capture").0
        };

        let myg0 = render_planet("myg", 0.0);
        let myg1 = render_planet("myg", 2.0);
        assert_ne!(myg0, myg1, "planet globe should rotate over time");
        if let Some(out) = std::env::var_os("OPENBF_GAL_PREVIEW_PNG") {
            let png = render::encode_png_rgb(&myg0, 640, 480).expect("encode png");
            std::fs::write(out, png).expect("write png");
        }

        for planet in [
            "geo", "myg", "cor", "fel", "kas", "uta", "nab", "mus", "kam", "dea", "pol", "tat",
            "yav", "hot",
        ] {
            let rgba = render_planet(planet, 0.1);
            let lit = rgba
                .chunks_exact(4)
                .filter(|px| px[0] > 20 || px[1] > 20 || px[2] > 20)
                .count();
            assert!(
                lit > 5000,
                "planet {planet} only lit {lit} pixels — framing or lighting broken"
            );
        }
    }
}
