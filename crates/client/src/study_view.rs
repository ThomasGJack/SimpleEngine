//! Vues d'étude d'un personnage (phase 181, composant `BodyStudy`) : muscles, squelette et
//! articulations dessinés à la place de la peau, ou sous une peau transparente ; carte de
//! déformation de la chair.

use anyhow::Result;
use glam::{Mat4, Vec3};
use se_anim::flesh::study::{PALETTE, Shown, StudyMesh, palette_image};
use se_anim::flesh::{BodySkin, FleshBody, StudyView};
use se_render::{
    FleshLook, GpuContext, ImageData, MaterialOverride, ModelData, ModelId, ModelInstance,
    Renderer3d, ShadingModel, Vertex3d,
};

/// Formes d'un corps étudié et leur modèle.
pub(crate) struct Study {
    shown: Shown,
    model: ModelId,
    mesh: StudyMesh,
    vertices: Vec<Vertex3d>,
    /// Les sommets ont changé depuis le dernier envoi.
    moved: bool,
}

fn vertices(mesh: &StudyMesh) -> impl Iterator<Item = Vertex3d> + '_ {
    mesh.vertices.iter().map(|v| Vertex3d {
        position: v.position.into(),
        normal: v.normal.into(),
        uv: v.ink.into(),
    })
}

impl Study {
    /// Formes de `flesh` dans la pose `pose`, envoyées dans l'emplacement `slot` s'il est libre.
    pub(crate) fn new(
        shown: Shown,
        (flesh, skin, pose): (&FleshBody, &BodySkin, &[Mat4]),
        (gpu, three): (&GpuContext, &mut Renderer3d),
        slot: Option<ModelId>,
    ) -> Result<Self> {
        let mut mesh = StudyMesh::default();
        mesh.rebuild(flesh, skin, pose, shown);
        let mut data = ModelData::plane(1.0, [1.0; 4]);
        data.images = vec![ImageData::from_rgba(
            PALETTE[0],
            PALETTE[1],
            palette_image(),
        )?];
        if let Some(material) = data.materials.first_mut() {
            material.base_color_texture = Some(0);
            material.roughness = 0.5;
        }
        let vertices: Vec<Vertex3d> = vertices(&mesh).collect();
        if let Some(target) = data.meshes.first_mut() {
            target.vertices.clone_from(&vertices);
            target.indices.clone_from(&mesh.indices);
            target.detail.clear();
        }
        let model = three.load_dynamic_model(gpu, &data, slot)?;
        Ok(Self {
            shown,
            model,
            mesh,
            vertices,
            moved: false,
        })
    }

    pub(crate) fn shows(&self, shown: Shown) -> bool {
        self.shown == shown
    }

    pub(crate) fn model(&self) -> ModelId {
        self.model
    }

    /// Refait les formes dans la pose de l'image à dessiner.
    pub(crate) fn follow(&mut self, flesh: &FleshBody, skin: &BodySkin, pose: &[Mat4]) {
        self.mesh.rebuild(flesh, skin, pose, self.shown);
        if self.mesh.vertices.len() == self.vertices.len() {
            self.vertices.clear();
            self.vertices.extend(vertices(&self.mesh));
            self.moved = true;
        }
    }

    /// Envoie les formes à la carte graphique.
    pub(crate) fn upload(
        &mut self,
        gpu: &GpuContext,
        three: &mut Renderer3d,
    ) -> Result<(), se_render::RenderError> {
        if !std::mem::take(&mut self.moved) {
            return Ok(());
        }
        three.update_mesh_vertices(gpu, self.model, 0, &self.vertices)?;
        let start = (Vec3::MAX, Vec3::MIN);
        let bounds = self.vertices.iter().fold(start, |(low, high), v| {
            let p = Vec3::from(v.position);
            (low.min(p), high.max(p))
        });
        three.set_model_bounds(self.model, bounds);
        Ok(())
    }
}

/// Aspect de la peau d'origine dans la vue `view`.
pub(crate) fn skin_look(view: StudyView) -> FleshLook {
    match view {
        StudyView::Skin => FleshLook::Skin,
        _ => FleshLook::Hidden,
    }
}

/// Pièce de peau dessinée en plus à la place de `piece`, qui est cachée.
pub(crate) fn skin_piece(view: StudyView, piece: &ModelInstance) -> Option<ModelInstance> {
    let (look, material) = match view {
        StudyView::Skin | StudyView::Muscles => return None,
        StudyView::Strain => (
            FleshLook::Strain,
            MaterialOverride {
                base_color: [1.0; 4],
                roughness: 0.55,
                ..MaterialOverride::default()
            },
        ),
        StudyView::Bones | StudyView::Inside => (
            FleshLook::Skin,
            MaterialOverride {
                shading: ShadingModel::Glass,
                base_color: [0.62, 0.78, 0.95, 1.0],
                roughness: 0.25,
                opacity: 0.12,
                ior: 1.02,
                ..MaterialOverride::default()
            },
        ),
    };
    let mut out = piece.clone();
    out.flesh = out.flesh.map(|f| se_render::FleshCells { look, ..f });
    out.material = Some(material);
    out.tint = [1.0; 4];
    Some(out)
}
