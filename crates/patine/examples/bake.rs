//! Calcule des fichiers `.sepatine` ou `.ptex` et range leurs cartes en PNG.
//!
//! `cargo run --release -p se_patine --example bake -- <dossier de sortie> <côté> <fichiers…>`

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

use se_patine::document::Document;
use se_patine::gpu::Baker;
use se_patine::program::Program;

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().unwrap_or_else(|| "/tmp".to_owned());
    let size = args.next().and_then(|s| s.parse().ok()).unwrap_or(512);
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
    else {
        println!("aucune carte graphique");
        return;
    };
    let descriptor = wgpu::DeviceDescriptor {
        required_limits: adapter.limits(),
        ..wgpu::DeviceDescriptor::default()
    };
    let Ok((device, queue)) = pollster::block_on(adapter.request_device(&descriptor)) else {
        println!("carte graphique refusée");
        return;
    };
    let mut baker = Baker::new(&device, &queue);
    for file in args {
        let name = Path::new(&file)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let start = Instant::now();
        let result = std::fs::read_to_string(&file)
            .map_err(|e| e.to_string())
            .and_then(|t| Document::read(&t).map_err(|e| e.to_string()))
            .and_then(|d| d.graph(&BTreeMap::new()).map_err(|e| e.to_string()))
            .and_then(|graph| Program::material(&graph).map_err(|e| e.to_string()))
            .and_then(|program| {
                baker
                    .run(&program, size, &|_| None)
                    .map_err(|e| e.to_string())
            });
        match result {
            Ok(maps) => {
                for (map, picture) in maps {
                    let path = format!("{out}/{name}_{}.png", map.name());
                    if let Err(error) = picture.save(&path) {
                        println!("{path} : {error}");
                    }
                }
                println!("{name} : {:.1} s", start.elapsed().as_secs_f32());
            }
            Err(error) => println!("{name} : {}", error.chars().take(600).collect::<String>()),
        }
    }
}
