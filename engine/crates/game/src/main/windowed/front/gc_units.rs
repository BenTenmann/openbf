//! The Galactic Conquest Units screen's soldiers (`ifs_freeform_purchase_unit`
//! [V], function numbers are the chunk's prototypes): one soldier of each
//! class the side can recruit, standing on a ring in the interface scene and
//! turning to the selected one.
//!
//! - The ring (main pc 0-7, f21-f24): the soldiers 0.5 rad apart on a
//!   circle centred 5.6 ahead and 0.8 below the eye, radius 2 and 3 for the
//!   selected one (pushed out in 0.5 s), the ring turning to the selected
//!   soldier in 0.3 s; each soldier turned about the vertical by his angle
//!   on the ring (f24's quaternion), so all face out from its centre.
//! - Lit by the purchase screens' interface light set (f4:
//!   `ScriptCB_SetIFaceLighting(ifs_purchase_lighting)`), a class the side
//!   owns at full colour and the others at 75 of 255 (f20,
//!   `ifs_purchase_bright_color` / `ifs_purchase_dark_color`).
//! - The interface scene's metres are the camera's: the soldiers stand as the
//!   spawn screens' do (`game::spawn_preview::place_at`), shrunk about the
//!   eye by [`UNIT_SHRINK`] so the ring (2.6 to 7.6 ahead) stands nearer than
//!   the map's planet at the closest zoom, the camera's near plane pulled in
//!   to [`UNIT_NEAR`] while it shows (the galaxy view's is 1).
//! - `[ours]` The console draws its interface models through a projection
//!   of their own, not recovered; through the map camera's 37.7 degree lens
//!   the front soldier would overflow the screen. The ring is squeezed
//!   across the view by the ratio of the lenses, which shows it exactly as
//!   through [`IFACE_TAN_HALF_FOV_Y`] (the play camera's default lens).
//!   replace: the interface scene's projection (the UI scene draw walk,
//!   `analysis/re-spawn-flow.md` §4.2's `FUN_005a3d40`).
//!
//! `[ours]` The soldiers play their idle stance; the console's per-class
//! select emote (`select_start` / `select_loop`, f22) is not played. A class
//! with no soldier model (the droideka) stands nobody. replace: the emote
//! clips through `game::animator`, a droideka through
//! `game::droideka::DekaVisuals`.

use std::path::Path;

use game::animator::Animator;
use game::soldier_vis::SoldierVisuals;
use game::walk::{ClassVisual, TeamTemplate};
use glam::{Mat4, Vec3};
use render::{Camera, DrawCmd, LightPath, Renderer, SkinnedDrawCmd};

/// The ring (module doc).
pub const UNIT_SPACING: f32 = 0.5;
pub const UNIT_RADIUS: f32 = 2.0;
pub const UNIT_RADIUS_SELECTED: f32 = 3.0;
pub const UNIT_TURN_SECONDS: f32 = 0.3;
pub const UNIT_SELECT_SECONDS: f32 = 0.5;
const UNIT_DOWN: f32 = 0.8;
const UNIT_AHEAD: f32 = 5.6;
/// `[ours]` The ring's scale about the eye (module doc): 0.26 to 0.76 from
/// the eye, inside the closest map planet's surface (about 0.9 at level 2).
/// The PS2 draws its interface scene apart from the map, so there is
/// nothing to measure. replace: an interface pass of its own.
pub const UNIT_SHRINK: f32 = 0.1;
/// `[ours]` The camera's near plane while the ring shows (`UNIT_SHRINK`).
pub const UNIT_NEAR: f32 = 0.05;
/// `[ours]` The interface scene's tan(fov_y / 2) (module doc): the BF2 play
/// camera's (`game::walk::PS2_TAN_HALF_FOV_Y_BF2`). measure: a console
/// frame of the Units screen, the front soldier's height in pixels.
pub const IFACE_TAN_HALF_FOV_Y: f32 = game::walk::PS2_TAN_HALF_FOV_Y_BF2;
/// An unowned class's colour (`ifs_purchase_dark_color` 75 of 255).
const DARK: f32 = 75.0 / 255.0;

/// One soldier of the ring this frame: his class's index in the loaded
/// list, his angle from straight ahead, his radius and whether the side owns
/// the class.
#[derive(Clone, Copy, Debug)]
pub(in super::super) struct UnitSoldier {
    pub class: usize,
    pub a: f32,
    pub radius: f32,
    pub owned: bool,
}

/// A side's ring soldiers: their visuals and an animator each.
pub(in super::super) struct UnitRing {
    faction: String,
    vis: SoldierVisuals,
    /// Whether each class loaded a soldier.
    drawn: Vec<bool>,
    animators: Vec<Animator>,
}

impl UnitRing {
    pub fn faction(&self) -> &str {
        &self.faction
    }

    /// The soldiers of `classes` (class names, in the ring's order) of
    /// `faction`, from the bake at `assets_dir`.
    pub fn load(r: &mut Renderer, assets_dir: &Path, faction: &str, classes: &[String]) -> Self {
        let db = game::roster::load_classdb(&assets_dir.join("classes"), "bf2", &[faction]);
        let built: Vec<Option<ClassVisual>> = classes
            .iter()
            .map(|c| {
                let db = db.as_ref().ok()?;
                game::roster::ClassRoster::build(db, c, 1, None)
                    .ok()
                    .filter(|cr| cr.geometry.is_some())
                    .map(|cr| ClassVisual::from_roster_with_held(&cr))
            })
            .collect();
        let drawn: Vec<bool> = built.iter().map(Option::is_some).collect();
        let visuals: Vec<ClassVisual> = built
            .into_iter()
            .zip(classes)
            .map(|(v, name)| {
                v.unwrap_or_else(|| ClassVisual {
                    name: name.clone(),
                    ..ClassVisual::default()
                })
            })
            .collect();
        let mut team = TeamTemplate::default_trooper();
        team.faction = faction.to_owned();
        if let Some(first) = visuals.iter().find(|v| v.geometry.is_some()) {
            team.name = first.name.clone();
            team.geometry = first.geometry.clone();
            team.weapon_geometry = first.weapon_geometry.clone();
        }
        if !visuals.is_empty() {
            team.classes = visuals;
        }
        let vis = SoldierVisuals::load(r, assets_dir, "bf2", &[team.clone(), team]);
        Self {
            faction: faction.to_owned(),
            vis,
            animators: vec![Animator::default(); drawn.len()],
            drawn,
        }
    }

    /// The ring's draws under `cam` (bodies, weapons), their clips stepped
    /// `dt`.
    pub fn draws(
        &mut self,
        cam: &Camera,
        soldiers: &[UnitSoldier],
        dt: f32,
    ) -> (Vec<SkinnedDrawCmd>, Vec<DrawCmd>) {
        // Interface draws are placed relative to the eye.
        let eye = Camera {
            position: Vec3::ZERO,
            ..*cam
        };
        // Across the view by the lenses' ratio (module doc).
        let k = (0.5 * cam.fov_y).tan() / IFACE_TAN_HALF_FOV_Y;
        let f = cam.forward().normalize_or_zero();
        let r = cam.right().normalize_or_zero();
        let frame = Mat4::from_cols(
            r.extend(0.0),
            r.cross(f).extend(0.0),
            (-f).extend(0.0),
            glam::Vec4::W,
        );
        let squeeze = frame * Mat4::from_scale(Vec3::new(k, k, 1.0)) * frame.transpose();
        let mut bodies = Vec::new();
        let mut guns = Vec::new();
        for s in soldiers {
            if !self.drawn.get(s.class).copied().unwrap_or(false) {
                continue;
            }
            let (sin, cos) = s.a.sin_cos();
            let at = Vec3::new(s.radius * sin, -UNIT_DOWN, UNIT_AHEAD - s.radius * cos);
            let model = squeeze * game::spawn_preview::place_at(&eye, at, s.a, UNIT_SHRINK);
            let Some(animator) = self.animators.get_mut(s.class) else {
                continue;
            };
            let Some((mut body, mut gun)) =
                self.vis.still_draws(animator, 0, s.class as u8, model, dt)
            else {
                continue;
            };
            let k = if s.owned { 1.0 } else { DARK };
            for c in body
                .iter_mut()
                .map(|d| (&mut d.color, &mut d.light))
                .chain(gun.iter_mut().map(|d| (&mut d.color, &mut d.light)))
            {
                c.0[..3].iter_mut().for_each(|v| *v *= k);
                *c.1 = LightPath::Iface;
            }
            bodies.extend(body);
            guns.extend(gun);
        }
        (bodies, guns)
    }
}
