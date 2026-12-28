//! `half.wgsl` : deux nombres en 16 bits, relus sur la carte graphique pour toutes les valeurs.

#![allow(clippy::unwrap_used)]

use se_render::GpuContext;
use wgpu::util::DeviceExt as _;

/// Valeur exacte d'un nombre en 16 bits.
fn exact(half: u32) -> f32 {
    let size = half & 0x7fff;
    let value = if size < 0x400 {
        size as f32 / 16_777_216.0
    } else {
        f32::from_bits((size << 13) + 0x3800_0000)
    };
    if half & 0x8000 == 0 { value } else { -value }
}

#[test]
fn every_half_number_survives_the_round_trip() {
    let gpu = GpuContext::new_headless().unwrap();
    let device = &gpu.device;
    // Chaque nombre fini, puis un point aux deux cinquièmes du suivant : il s'arrondit au premier.
    let finite = |h: &u32| h & 0x7fff < 0x7c00;
    let halves: Vec<u32> = (0..0x1_0000).filter(finite).collect();
    let mut input: Vec<f32> = halves.iter().map(|&h| exact(h)).collect();
    let between = halves.iter().map(|&h| {
        let next = if finite(&(h + 1)) && h & 0x7fff != 0x7bff {
            h + 1
        } else {
            h
        };
        exact(h) + (exact(next) - exact(h)) * 0.4
    });
    input.extend(between);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("half"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("../src/three/half.wgsl"),
                "
                @group(0) @binding(0) var<storage, read> values: array<f32>;
                @group(0) @binding(1) var<storage, read_write> found: array<vec2<u32>>;
                @compute @workgroup_size(64)
                fn main(@builtin(global_invocation_id) id: vec3<u32>) {
                    if id.x >= arrayLength(&values) { return; }
                    let bits = pack_halves(vec2<f32>(1.0, values[id.x]));
                    found[id.x] = vec2<u32>(bits >> 16u, bitcast<u32>(unpack_halves(bits).y));
                }"
            )
            .into(),
        ),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    let bytes: Vec<u8> = input.iter().flat_map(|v| v.to_le_bytes()).collect();
    let values = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &bytes,
        usage: wgpu::BufferUsages::STORAGE,
    });
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: input.len() as u64 * 8,
            usage,
            mapped_at_creation: false,
        })
    };
    let found = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let read = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: values.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: found.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups((input.len() as u32).div_ceil(64), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&found, 0, &read, 0, read.size());
    gpu.queue.submit([encoder.finish()]);
    read.slice(..)
        .map_async(wgpu::MapMode::Read, |done| done.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = read.slice(..).get_mapped_range().unwrap().to_vec();
    let word = |at: usize| u32::from_le_bytes(data[at * 4..at * 4 + 4].try_into().unwrap());
    for (i, given) in input.iter().enumerate() {
        let half = halves[i % halves.len()];
        let (packed, value) = (word(i * 2), f32::from_bits(word(i * 2 + 1)));
        assert_eq!(
            packed, half,
            "{given} rangé en {packed:#x} au lieu de {half:#x}"
        );
        assert_eq!(value, exact(half), "{half:#x} relu {value}");
    }
}
