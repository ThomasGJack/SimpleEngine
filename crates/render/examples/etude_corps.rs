//! Essai : vues d'étude d'un corps au repos ou accroupi.
use anyhow::Result;
use glam::{Mat4, Quat, Vec3};
use se_anim::flesh::study::{PALETTE, Shown, StudyMesh, palette_image};
use se_anim::flesh::{Build, FleshBody};
use se_render::*;
fn main() -> Result<()> {
    let out = std::env::args().nth(1).unwrap_or("/tmp/w/shots".into());
    let model = ModelData::from_glb_file("assets/models/corps_reference.glb")?;
    let sk = &model.skeleton;
    let body = sk.body.clone().ok_or_else(|| anyhow::anyhow!("corps"))?;
    let mut r = OffscreenRenderer::new(560, 1000)?;
    let ground = r.load_model(&ModelData::plane(20.0, [0.35, 0.37, 0.4, 1.0]))?;
    let mut flesh = FleshBody::new(sk, Build::default()).ok_or_else(|| anyhow::anyhow!("chair"))?;
    for (name, bend) in [("debout", 0.0f32), ("plie", 45.0)] {
        let mut pose = se_anim::LocalPose::rest(sk);
        for (i, node) in sk.nodes.iter().enumerate() {
            let t = match node.name.split('.').next().unwrap_or("") {
                "cuisse" => bend,
                "tibia" => -2.0 * bend,
                "pied" => bend,
                "avant-bras" => 1.6 * bend,
                _ => continue,
            };
            pose.nodes[i].rotation *= Quat::from_rotation_x(t.to_radians());
        }
        let mut p = Vec::new();
        se_anim::palette(sk, &pose.globals(sk, Mat4::IDENTITY), &mut p);
        for _ in 0..60 {
            flesh.pull(Err(0.0), &body, &Mat4::IDENTITY, &p, 80.0, 1.0 / 60.0);
        }
        let mut mesh = StudyMesh::default();
        for (view, shown) in [
            (
                "muscles",
                Shown {
                    muscles: true,
                    bones: true,
                    joints: false,
                },
            ),
            (
                "os",
                Shown {
                    muscles: false,
                    bones: true,
                    joints: true,
                },
            ),
        ] {
            let start = std::time::Instant::now();
            mesh.rebuild(&flesh, &body, &p, shown);
            println!("{} sommets, {:?}", mesh.vertices.len(), start.elapsed());
            let mut data = ModelData::plane(1.0, [1.0; 4]);
            data.images = vec![ImageData::from_rgba(
                PALETTE[0],
                PALETTE[1],
                palette_image(),
            )?];
            data.materials[0].base_color_texture = Some(0);
            data.materials[0].roughness = 0.45;
            data.meshes[0].vertices = mesh
                .vertices
                .iter()
                .map(|v| Vertex3d {
                    position: v.position.into(),
                    normal: v.normal.into(),
                    uv: v.ink.into(),
                })
                .collect();
            data.meshes[0].indices = mesh.indices.clone();
            data.meshes[0].detail.clear();
            let id = r.load_model(&data)?;
            let instances = [
                ModelInstance::new(
                    ground,
                    Mat4::from_translation(Vec3::Y * if bend > 0.0 { 0.25 } else { 0.0 }),
                ),
                ModelInstance::new(id, Mat4::IDENTITY),
            ];
            for (side, eye) in [
                ("face", Vec3::new(0.5, 1.1, -2.6)),
                ("dos", Vec3::new(-0.8, 1.1, 2.5)),
            ] {
                let camera = Camera3d::look_at(eye, Vec3::new(0.0, 0.92, 0.0));
                std::fs::write(
                    format!("{out}/etude-{name}-{view}-{side}.png"),
                    r.render_3d(&Frame3d::new(camera, &instances))?.to_png()?,
                )?;
            }
        }
    }
    Ok(())
}
