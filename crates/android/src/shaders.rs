//! Cache de shaders du pilote Vulkan, que `client::shader_cache` garde d'un lancement à l'autre.
//! `wgpu` demande une fonction `unsafe` pour l'ouvrir : elle reste dans ce paquet.

/// Ouvre un cache pour `device`, rempli avec `kept`.
pub fn open(device: &wgpu::Device, kept: Option<&[u8]>) -> Option<wgpu::PipelineCache> {
    // SAFETY : `kept` vient de `PipelineCache::get_data` au lancement précédent. Il est lu dans le
    // dossier privé de l'application, son empreinte est vérifiée, et wgpu refuse les données d'un
    // autre pilote (`fallback` : il repart alors d'un cache vide).
    let cache = unsafe {
        device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
            label: Some("simpleengine.shaders"),
            data: kept,
            fallback: true,
        })
    };
    Some(cache)
}
