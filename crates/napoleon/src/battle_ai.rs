//! The battle AI hook: `ntw_ai` controls the non-player army (`BattleSim::enemy_side`) in the battle.
//!
//! `--ai on|off` (default on). With `off`, that side uses the model's own PLACEHOLDER default
//! behaviour (advance on the nearest enemy and fire at will).
//!
//! The AI runs in `FixedPreUpdate`, i.e. right before each 0.1 s model tick in `FixedUpdate`,
//! and only gives orders through the model's public order functions (deterministic).

use bevy::prelude::*;
use ntw_ai::battle::BattleAi;

use crate::GameMode;
use crate::battle::BattleSim;

/// Whether the AI is on, from `--ai on|off`.
#[derive(Resource, Clone, Copy)]
pub struct AiSettings {
    /// True: the AI controls the alliance that is not the player's (`BattleSim::enemy_side`).
    pub enabled: bool,
}

/// The AI state for the current battle, plus which battle it belongs to.
#[derive(Resource)]
struct AiState {
    ai: BattleAi,
    /// The alliance it plays: the one that is not the player's (`BattleSim::enemy_side`).
    side: u8,
    seed: u32,
    last_tick: u32,
}

/// Registers the AI system.
pub struct BattleAiPlugin {
    enabled: bool,
}

impl BattleAiPlugin {
    /// Reads `--ai on|off` (default on).
    pub fn from_args(args: &[String]) -> Self {
        let off = args
            .iter()
            .position(|a| a == "--ai")
            .and_then(|i| args.get(i + 1))
            .is_some_and(|v| v.eq_ignore_ascii_case("off"));
        BattleAiPlugin { enabled: !off }
    }
}

impl Plugin for BattleAiPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(AiSettings { enabled: self.enabled })
            .add_systems(FixedPreUpdate, run_ai.run_if(in_state(GameMode::Battle)))
            .add_systems(PostUpdate, ai_harness.run_if(in_state(GameMode::Battle)));
    }
}

/// Gives the AI side its orders for the coming tick. A new AI is made when the battle is
/// restarted (new seed, or the tick counter went back).
fn run_ai(
    mut commands: Commands,
    settings: Res<AiSettings>,
    sim: Option<ResMut<BattleSim>>,
    state: Option<ResMut<AiState>>,
) {
    if !settings.enabled {
        return;
    }
    let Some(mut sim) = sim else { return };
    // The AI gives orders only while the battle runs (not during deployment, not once decided).
    if sim.phase() != crate::battle::BattlePhase::Conflict {
        return;
    }
    let tick = sim.battle.tick;
    let seed = sim.seed;
    match state {
        Some(mut s) if s.seed == seed && s.last_tick <= tick && s.side == sim.enemy_side() => {
            s.ai.update(&mut sim.battle);
            s.last_tick = tick;
        }
        _ => {
            let side = sim.enemy_side();
            let mut ai = BattleAi::new(&[side]);
            ai.update(&mut sim.battle);
            commands.insert_resource(AiState { ai, side, seed, last_tick: tick });
        }
    }
}

/// Test harness for checking the AI without playing:
/// - `NAPOLEON_AI_SPEED=<x>` runs the battle clock x times faster (Bevy caps a frame at 0.25 s);
/// - `NAPOLEON_AI_SHOT=<file.png>@<seconds>` saves a screenshot at that battle time and quits;
/// - `NAPOLEON_AI_TRACE=<seconds>` logs, every that many battle seconds, each side's centre,
///   the closest enemy distance, units firing / in melee / running, men left and the AI's state;
/// - `NAPOLEON_AI_EXIT_AT_END=1` quits 2 real seconds after the battle is decided.
#[allow(clippy::too_many_arguments)] // Bevy system parameters
fn ai_harness(
    sim: Option<Res<BattleSim>>,
    state: Option<Res<AiState>>,
    mut time: ResMut<Time<Virtual>>,
    mut last: Local<Option<f32>>,
    mut shot: Local<Option<f32>>,
    saved: Local<crate::screenshot::ShotOutcome>,
    mut over_at: Local<Option<f32>>,
    real: Res<Time<Real>>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(sim) = sim else { return };
    if sim.phase() == crate::battle::BattlePhase::Finished && std::env::var_os("NAPOLEON_AI_EXIT_AT_END").is_some() {
        let t = *over_at.get_or_insert(real.elapsed_secs());
        if real.elapsed_secs() > t + 2.0 {
            info!("Harness: battle decided, exiting (NAPOLEON_AI_EXIT_AT_END)");
            exit.write(AppExit::Success);
        }
    }
    // Runs after the battle input system (Update) has set the clock speed for this frame.
    if let Some(x) = std::env::var("NAPOLEON_AI_SPEED").ok().and_then(|s| s.parse::<f32>().ok()) {
        time.set_relative_speed(x.max(0.1));
    }
    // `NAPOLEON_AI_SHOT=<file.png>@<battle seconds>`: one screenshot at that battle time, then quit.
    if let Ok(spec) = std::env::var("NAPOLEON_AI_SHOT")
        && let Some((file, secs)) = spec.rsplit_once('@')
        && let Ok(secs) = secs.parse::<f32>()
    {
        match *shot {
            None if sim.battle.time_seconds() >= secs => {
                saved.request(&mut commands, std::path::PathBuf::from(file));
                *shot = Some(real.elapsed_secs());
            }
            // Quit once the picture is on disk; a failed write or 15 real seconds without a
            // picture exit with an error so a harness run does not look like a success.
            Some(t) => {
                if let Some(e) = saved.exit(real.elapsed_secs() - t, "NAPOLEON_AI_SHOT", std::path::Path::new(file)) {
                    exit.write(e);
                }
            }
            None => {}
        }
    }
    let Some(every) = std::env::var("NAPOLEON_AI_TRACE").ok().and_then(|s| s.parse::<f32>().ok()) else { return };
    let t = sim.battle.time_seconds();
    if last.is_some_and(|l| t < l + every && t >= l) {
        return;
    }
    *last = Some(t);
    let b = &sim.battle;
    let mut parts = Vec::new();
    for side in 0..2u8 {
        let us: Vec<_> = b.units.iter().filter(|u| u.side == side && u.men > 0).collect();
        if us.is_empty() {
            parts.push(format!("side {side}: none"));
            continue;
        }
        let n = us.len() as f32;
        let c = us.iter().fold((0.0, 0.0), |a, u| (a.0 + u.position.0 / n, a.1 + u.position.1 / n));
        let closest = us
            .iter()
            .flat_map(|u| b.units.iter().filter(move |e| e.side != side && e.men > 0).map(move |e| ((u.position.0 - e.position.0).powi(2) + (u.position.1 - e.position.1).powi(2)).sqrt()))
            .fold(f32::INFINITY, f32::min);
        let volleys: u32 = us.iter().map(|u| u.volleys_fired).sum();
        parts.push(format!(
            "side {side}: centre ({:.0}, {:.0}) closest enemy {closest:.0} m, men {}, volleys {volleys}, melee {}, running {}",
            c.0,
            c.1,
            us.iter().map(|u| u.men).sum::<u32>(),
            us.iter().filter(|u| u.in_melee).count(),
            us.iter().filter(|u| u.running).count(),
        ));
    }
    let ai = state.and_then(|s| s.ai.alliance(s.side).map(|a| a.status())).unwrap_or_default();
    info!("AI trace t={t:.0}s: {} | {ai}", parts.join(" | "));
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use ntw_sim::battle::fatigue::KvFatigue;
    use ntw_sim::battle::model::{Battle, LandUnit};
    use ntw_sim::battle::morale::KvMorale;

    /// The AI plays the side that is not the player's, and a new AI takes over when the player's
    /// side changes (PR #6 review: not tested).
    #[test]
    fn the_ai_plays_the_side_that_is_not_the_players() {
        let mut sim = BattleSim::new(Battle::new(1, KvMorale::default(), KvFatigue::default()), 1);
        for (id, side) in [(1, 0), (2, 1)] {
            sim.add_unit(LandUnit::new(id, side, 100, (0.0, 100.0 * f32::from(side))), crate::battle::UnitInfo { id, ..Default::default() });
        }
        sim.battle.deploying = false;
        let mut world = World::new();
        world.insert_resource(AiSettings { enabled: true });
        world.insert_resource(sim);
        world.run_system_once(run_ai).unwrap();
        assert_eq!(world.resource::<AiState>().side, 1);
        world.resource_mut::<BattleSim>().set_player_side(1);
        world.run_system_once(run_ai).unwrap();
        assert_eq!(world.resource::<AiState>().side, 0);
    }
}
