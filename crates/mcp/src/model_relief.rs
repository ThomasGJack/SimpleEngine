//! Outil `model_relief` : vrai creux d'une matière de modèle 3D, par carte de hauteur.

use se_command::Command;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, confirmed, json_text, safe_path};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

pub(crate) fn def() -> ToolDef {
    ToolDef {
        name: "model_relief",
        description: "Donne un vrai creux à une matière d'un modèle 3D .glb : vus de près, les joints d'un mur, les fentes d'une écorce ou les trous d'un sol s'enfoncent et se font de l'ombre, sans polygone de plus. Pour les surfaces où rien n'est posé et dont le bord ne se voit pas : pavés, briques, gravier, écorce, terre craquelée ; un rebord, un cadre ou une moulure restent en vrais polygones. `depth` : distance en mètres entre le point le plus haut (au ras du maillage) et le fond, un cinquième de la taille de l'image au plus ; 0 retire le creux. `height` : image PNG de hauteur, blanc en haut, noir au fond, posée comme les autres images de la matière ; sans elle, la hauteur est retrouvée à partir de la normal map du modèle, ou reste celle déjà rangée dans le fichier. Le fichier est réécrit : `confirm: true`, ou `output` pour en créer un autre. Renvoie la hauteur utilisée. Annulable. Pour une matière Patine, le creux est déjà là : patine_edit, action settings {depth}. Réglage de l'image : set_render_effect relief.",
        schema: object(
            json!({
                "path": { "type": "string", "description": "Modèle .glb, relatif aux assets" },
                "material": { "type": "string", "description": "Nom de la matière (inspect_model les liste) ; inutile s'il n'y en a qu'une" },
                "depth": { "type": "number", "minimum": 0, "description": "Mètres : 0.01 pour des briques, 0.03 pour des pavés, 0.05 pour un mur de pierres" },
                "height": { "type": "string", "description": "PNG de hauteur, relatif aux assets" },
                "output": { "type": "string", "description": "Fichier .glb à écrire ; défaut : le même" },
                "confirm": { "type": "boolean" }
            }),
            &["path", "depth"],
        ),
        permission: Permission::Scenes,
        hints: ToolHints::OVERWRITE,
    }
}

impl ToolContext<'_> {
    pub(crate) fn model_relief(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?;
        let text = |key: &str| args.get(key).and_then(Value::as_str);
        let depth = (args.get("depth").and_then(Value::as_f64))
            .filter(|d| d.is_finite() && *d >= 0.0)
            .ok_or("« depth » : nombre de mètres attendu, 0 ou plus")?;
        let output = text("output").unwrap_or(rel);
        let path = safe_path(self.assets_root, output, "glb")?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {output} » existe déjà. Rappeler model_relief avec \"confirm\": true pour le réécrire, ou donner un autre « output »"
            ));
        }
        let bytes = std::fs::read(safe_path(self.assets_root, rel, "glb")?)
            .map_err(|e| format!("modèle « {rel} » illisible : {e}"))?;
        let height = match text("height") {
            None => None,
            Some(image) => Some(
                image::open(safe_path(self.assets_root, image, "png")?)
                    .map_err(|e| format!("image « {image} » illisible : {e}"))?
                    .into_luma8(),
            ),
        };
        let carved = se_assetpipe::relief::carve_glb(
            &bytes,
            text("material").unwrap_or(""),
            height.as_ref(),
            depth as f32,
        )
        .map_err(|e| e.to_string())?;
        self.execute(
            client,
            "model_relief",
            Command::WriteFile {
                path: path.to_string_lossy().into_owned(),
                contents: Some(carved.bytes),
            },
        )?;
        let mut content = Vec::new();
        if let Some(height) = &carved.height {
            let size = height.width().max(height.height()).min(512);
            let shown = image::DynamicImage::ImageLuma8(height.clone())
                .thumbnail(size, size)
                .into_rgba8();
            content.push(ToolContent::Png(
                se_patine::preview::png(&shown).map_err(|e| e.to_string())?,
            ));
        }
        content.push(json_text(&json!({
            "path": output,
            "material": carved.material,
            "depth": depth,
            "image_covers_m": carved.meters,
            "height": match (&height, &carved.height) {
                (Some(_), _) => "image donnée",
                (None, Some(_)) => "retrouvée à partir de la normal map",
                (None, None) => "inchangée",
            },
            "next": "screenshot de près et en biais pour voir le creux (coupé en qualité basse)",
        })));
        Ok((
            content,
            format!(
                "matière « {} » de « {output} » : creux de {depth} m",
                carved.material
            ),
        ))
    }
}
