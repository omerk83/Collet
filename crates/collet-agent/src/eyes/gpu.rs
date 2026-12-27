//! One graphics device for pictures, made when the first one is asked for.

use std::sync::{Mutex, OnceLock, PoisonError};

use collet_viewport::{BodyGeometry, Bounds, Camera, Renderer, Style};
use image::ImageEncoder;

pub(super) struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Mutex<Renderer>,
}

/// The device, or why there is none. Software adapters count (`force_fallback_adapter`), so a
/// machine without a graphics card still draws.
pub(super) fn get() -> Result<&'static Gpu, String> {
    static GPU: OnceLock<Result<Gpu, String>> = OnceLock::new();
    GPU.get_or_init(open).as_ref().map_err(Clone::clone)
}

fn open() -> Result<Gpu, String> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle().with_env());
    let adapter = [false, true]
        .into_iter()
        .find_map(|fallback| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                force_fallback_adapter: fallback,
                ..wgpu::RequestAdapterOptions::default()
            }))
            .ok()
        })
        .ok_or("this machine has no graphics adapter, so no picture can be drawn")?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .map_err(|e| format!("the graphics device could not be opened: {e}"))?;
    let renderer = Mutex::new(Renderer::new(&device));
    Ok(Gpu {
        device,
        queue,
        renderer,
    })
}

impl Gpu {
    /// The bodies as `camera` sees them, fitted into the picture, as PNG bytes; and the box
    /// around them.
    pub(super) fn draw(
        &self,
        bodies: &[BodyGeometry],
        camera: &mut Camera,
        size: [u32; 2],
    ) -> Result<(Vec<u8>, Option<Bounds>), String> {
        let mut renderer = self.renderer.lock().unwrap_or_else(PoisonError::into_inner);
        renderer.set_bodies(&self.device, bodies);
        let bounds = renderer.bounds();
        if let Some(bounds) = bounds {
            camera.fit(bounds, f64::from(size[0]) / f64::from(size[1]));
        }
        renderer.render(
            &self.device,
            &self.queue,
            size,
            camera,
            &Style::default(),
            &[],
        );
        let (pixels, [width, height]) = renderer
            .read(&self.device, &self.queue)
            .ok_or("the picture could not be read back from the graphics device")?;
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
            .map_err(|e| format!("encoding the picture: {e}"))?;
        Ok((png, bounds))
    }
}
