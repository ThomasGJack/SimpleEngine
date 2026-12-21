//! Banc de la phase 102 : 1000 entités scriptées tournent 200 ticks, avec la compilation
//! native de Luau puis sans, et le rapport de budget par script.
//!
//! `cargo run --release -p se_script --example banc_scripts [entités] [ticks]`
//!
//! Sortie : un JSON (temps moyen et pire tick des scripts, ms ; compilation à froid et
//! depuis le cache de bytecode).

use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result};
use se_core::Engine;
use se_ecs::Transform;
use se_script::{Script, ScriptHost, register_script_component, run_scripts};

const WALK: &str = r#"--!strict
local SPEED: number = 1.5

function on_tick(self: number, dt: number)
    local t = entity.get(self, "Transform")
    local a = world.tick() * 0.05 + self
    t.translation[1] += math.cos(a) * SPEED * dt
    t.translation[2] += math.sin(a) * SPEED * dt
    entity.set(self, "Transform", t)
end
"#;

const THINK: &str = r#"--!strict
local WEIGHTS = { 0.3, -0.2, 0.8, 0.1, -0.5, 0.25, 0.6, -0.7 }

local function score(x: number, y: number): number
    local s = 0
    for i, w in WEIGHTS do
        s += w * math.sin(x * i + y)
    end
    return s
end

function on_tick(self: number, dt: number)
    if (world.tick() + self) % 4 ~= 0 then
        return
    end
    local t = entity.get(self, "Transform")
    local best, best_i = -math.huge, 0
    for i = 1, 16 do
        local s = score(t.translation[1] + i, t.translation[2])
        if s > best then
            best, best_i = s, i
        end
    end
    t.rotation = best_i * 0.1
    entity.set(self, "Transform", t)
end
"#;

const IDLE: &str = r#"--!strict
function on_tick(self: number, dt: number)
    local t = entity.get(self, "Transform")
    t.scale[1] = 1 + 0.05 * math.sin(world.tick() * 0.2)
    entity.set(self, "Transform", t)
end
"#;

struct Run {
    avg_ms: f64,
    worst_ms: f64,
    load_ms: f64,
}

fn run(dir: &Path, entities: usize, ticks: u64, native: bool) -> Result<(Run, String)> {
    let mut engine = Engine::new(20.0)?;
    register_script_component(&mut engine.registry)?;
    let mut host = ScriptHost::new(dir.to_path_buf(), engine.registry.clone())?;
    host.set_native(native);
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    for i in 0..entities {
        let script = match i % 4 {
            0 | 1 => "walk.luau",
            2 => "think.luau",
            _ => "idle.luau",
        };
        engine
            .world
            .spawn((Transform::from_xy(i as f32, 0.0), Script::new(script)));
    }
    let t = Instant::now();
    engine.run_ticks(1);
    let load_ms = t.elapsed().as_secs_f64() * 1e3;
    if let Some(mut host) = engine.world.get_non_send_mut::<ScriptHost>() {
        host.reset_script_report();
    }
    engine.run_ticks(ticks);
    let host = engine
        .world
        .get_non_send::<ScriptHost>()
        .context("hôte de scripts absent")?;
    let report = host.script_report();
    Ok((
        Run {
            avg_ms: report.avg_tick_us / 1e3,
            worst_ms: report.max_tick_us / 1e3,
            load_ms,
        },
        serde_json::to_string(&report.scripts)?,
    ))
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let entities: usize = args.next().map_or(Ok(1000), |a| a.parse())?;
    let ticks: u64 = args.next().map_or(Ok(200), |a| a.parse())?;
    let dir = std::env::temp_dir().join(format!("se_banc_scripts_{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("walk.luau"), WALK)?;
    std::fs::write(dir.join("think.luau"), THINK)?;
    std::fs::write(dir.join("idle.luau"), IDLE)?;

    // Compilation : à froid, puis depuis le cache disque (redémarrage du serveur).
    let cache = dir.join("cache");
    let names = ["walk.luau", "think.luau", "idle.luau"];
    let registry = {
        let mut e = Engine::new(20.0)?;
        register_script_component(&mut e.registry)?;
        e.registry
    };
    let mut cold = ScriptHost::new(dir.clone(), registry.clone())?;
    cold.set_bytecode_cache_dir(Some(cache.clone()));
    let t = Instant::now();
    cold.precompile(names);
    let compile_cold_us = t.elapsed().as_secs_f64() * 1e6;
    let mut warm = ScriptHost::new(dir.clone(), registry)?;
    warm.set_bytecode_cache_dir(Some(cache));
    let t = Instant::now();
    warm.precompile(names);
    let compile_cached_us = t.elapsed().as_secs_f64() * 1e6;

    let (native, scripts) = run(&dir, entities, ticks, true)?;
    let (interp, _) = run(&dir, entities, ticks, false)?;
    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "{{\"entities\":{entities},\"ticks\":{ticks},\
         \"native\":{{\"avg_ms\":{:.3},\"worst_ms\":{:.3},\"first_tick_ms\":{:.3}}},\
         \"interpreted\":{{\"avg_ms\":{:.3},\"worst_ms\":{:.3},\"first_tick_ms\":{:.3}}},\
         \"speedup\":{:.2},\"budget_ms\":5.0,\"within_budget\":{},\
         \"compile_cold_us\":{compile_cold_us:.0},\"compile_cached_us\":{compile_cached_us:.0},\
         \"scripts\":{scripts}}}",
        native.avg_ms,
        native.worst_ms,
        native.load_ms,
        interp.avg_ms,
        interp.worst_ms,
        interp.load_ms,
        interp.avg_ms / native.avg_ms.max(1e-9),
        native.avg_ms <= 5.0,
    );
    Ok(())
}
