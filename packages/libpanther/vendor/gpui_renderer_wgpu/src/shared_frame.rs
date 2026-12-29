//! PANTHER: hands a rendered frame to another Vulkan device on the same GPU without reading it back (Linux).
//!
//! The frame is copied on the GPU into an image whose memory is exported as an `OPAQUE_FD`, and a `SYNC_FD` that signals
//! when the copy is done goes with it. The receiver must create its image the same way (see `pixels::Memory::OpaqueFd`):
//! 2D, one mip level, `OPTIMAL`, `TRANSFER_DST | SAMPLED`, a dedicated allocation of the same size and memory type. The
//! image stays in the `GENERAL` layout, and its ownership moves through `QUEUE_FAMILY_EXTERNAL`.

use std::os::fd::{FromRawFd as _, OwnedFd};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use ash::{khr, vk};
use wgpu::hal::api::Vulkan;

use crate::WgpuContext;

const MEMORY: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD;
const SIGNAL: vk::ExternalSemaphoreHandleTypeFlags = vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD;

/// A frame another device can open. It is not written again while a clone of `lease` is alive.
pub struct SharedFrame {
    pub width: u32,
    pub height: u32,
    /// The memory order is B, G, R, A rather than R, G, B, A. The alpha is premultiplied.
    pub bgra: bool,
    /// The image's memory. The same image always comes with the same descriptor.
    pub memory: Arc<OwnedFd>,
    pub size: u64,
    pub memory_type: u32,
    /// Signals when the frame is complete. `None` if it already is.
    pub ready: Option<OwnedFd>,
    pub lease: Arc<()>,
}

/// The images a renderer hands out in turn, all of one size.
// ponytail: no limit on their number. It grows until the receiver returns one, which is three or four in practice.
pub(crate) struct SharedImages {
    /// Keeps the Vulkan device alive while the raw objects below exist.
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    raw: ash::Device,
    memory_fd: khr::external_memory_fd::Device,
    semaphore_fd: khr::external_semaphore_fd::Device,
    queue_family: u32,
    /// The memory types that live on the GPU.
    local_memory: u32,
    /// Signalled by each copy and emptied by exporting it.
    signal: vk::Semaphore,
    images: Vec<SharedImage>,
    size: (u32, u32),
    last: Option<wgpu::SubmissionIndex>,
}

struct SharedImage {
    image: vk::Image,
    memory: vk::DeviceMemory,
    fd: Arc<OwnedFd>,
    size: u64,
    memory_type: u32,
    lease: Arc<()>,
}

/// Opens a device that can also export semaphores. `None` if this adapter cannot (the caller opens a plain one).
pub(crate) fn open_device(
    adapter: &wgpu::Adapter,
    descriptor: &wgpu::DeviceDescriptor<'_>,
) -> Option<(wgpu::Device, wgpu::Queue)> {
    let name = khr::external_semaphore_fd::NAME;
    // SAFETY: the raw handles are only used while the guard lives, and the extension is only added if it is supported.
    let opened = unsafe {
        let hal = adapter.as_hal::<Vulkan>()?;
        if !hal.physical_device_capabilities().supports_extension(name) {
            return None;
        }
        hal.open_with_callback(
            descriptor.required_features,
            &descriptor.required_limits,
            &descriptor.memory_hints,
            Some(Box::new(|args| args.extensions.push(name))),
        )
    };
    // SAFETY: the device was opened from this adapter with the features of `descriptor`.
    let created = opened
        .map_err(anyhow::Error::from)
        .and_then(|open| Ok(unsafe { adapter.create_device_from_hal(open, descriptor) }?));
    created
        .inspect_err(|error| log::warn!("Cannot open a device that shares frames: {error:#}"))
        .ok()
}

impl SharedImages {
    /// Fails unless `context` draws on `gpu` (its `deviceUUID` followed by its `driverUUID`).
    pub fn new(context: &WgpuContext, gpu: [u8; 32]) -> anyhow::Result<Self> {
        // SAFETY: the raw handles are used while the device they belong to is alive (`Self::device`).
        unsafe {
            let hal = (context.device.as_hal::<Vulkan>()).context("not drawn with Vulkan")?;
            for name in [
                khr::external_memory_fd::NAME,
                khr::external_semaphore_fd::NAME,
            ] {
                anyhow::ensure!(
                    hal.enabled_device_extensions().contains(&name),
                    "the drawing device lacks {name:?}"
                );
            }
            let instance = hal.shared_instance().raw_instance();
            let physical = hal.raw_physical_device();
            let mut ids = vk::PhysicalDeviceIDProperties::default();
            let mut props = vk::PhysicalDeviceProperties2::default().push_next(&mut ids);
            instance.get_physical_device_properties2(physical, &mut props);
            anyhow::ensure!(
                gpu[..16] == ids.device_uuid && gpu[16..] == ids.driver_uuid,
                "panels are drawn on another GPU than the VR runtime's"
            );
            let types = instance.get_physical_device_memory_properties(physical);
            let local_memory = (types.memory_types_as_slice().iter().enumerate())
                .filter(|(_, t)| (t.property_flags).contains(vk::MemoryPropertyFlags::DEVICE_LOCAL))
                .fold(0, |bits, (i, _)| bits | 1 << i);
            let raw = hal.raw_device().clone();
            let mut export = vk::ExportSemaphoreCreateInfo::default().handle_types(SIGNAL);
            let info = vk::SemaphoreCreateInfo::default().push_next(&mut export);
            let signal = raw.create_semaphore(&info, None)?;
            Ok(Self {
                memory_fd: khr::external_memory_fd::Device::new(instance, &raw),
                semaphore_fd: khr::external_semaphore_fd::Device::new(instance, &raw),
                device: context.device.clone(),
                queue: context.queue.clone(),
                raw,
                queue_family: hal.queue_family_index(),
                local_memory,
                signal,
                images: Vec::new(),
                size: (0, 0),
                last: None,
            })
        }
    }

    /// Copies `source` into a free image without waiting for the GPU.
    pub fn share(&mut self, source: &wgpu::Texture) -> anyhow::Result<SharedFrame> {
        let bgra = match source.format() {
            wgpu::TextureFormat::Rgba8Unorm => false,
            wgpu::TextureFormat::Bgra8Unorm => true,
            other => anyhow::bail!("cannot share a {other:?} frame"),
        };
        let size = (source.width(), source.height());
        if self.size != size {
            self.clear();
            self.size = size;
        }
        let free = (self.images.iter()).position(|i| Arc::strong_count(&i.lease) == 1);
        let index = match free {
            Some(index) => index,
            None => {
                let image = self.create(size, bgra)?;
                self.images.push(image);
                self.images.len() - 1
            }
        };
        let image = &self.images[index];

        // wgpu records its own commands when the encoder is finished but raw ones at once, so each kind gets an encoder.
        let encoder = || {
            let label = Some("shared_frame_encoder");
            (self.device).create_command_encoder(&wgpu::CommandEncoderDescriptor { label })
        };
        let mut before = encoder();
        before.transition_resources(
            std::iter::empty(),
            std::iter::once(wgpu::TextureTransition {
                texture: source,
                selector: None,
                state: wgpu::TextureUses::COPY_SRC,
            }),
        );
        let mut copy = encoder();
        // SAFETY: the source is in the COPY_SRC state (above) and stays alive until this submission is done, as `before` uses
        // it. Nobody else uses the target: its lease is free. The semaphore is unsignalled: every signal is exported below.
        unsafe {
            let source = (source.as_hal::<Vulkan>())
                .context("not drawn with Vulkan")?
                .raw_handle();
            copy.as_hal_mut::<Vulkan, _, _>(|encoder| {
                let encoder = encoder.context("cannot record the copy")?;
                self.record(encoder.raw_handle(), source, image.image);
                anyhow::Ok(())
            })?;
            (self.queue.as_hal::<Vulkan>())
                .context("not drawn with Vulkan")?
                .add_signal_semaphore(self.signal, None);
        }
        let submitted = self.queue.submit([before.finish(), copy.finish()]);
        self.last = Some(submitted.context("the copy was not submitted")?);

        let info = vk::SemaphoreGetFdInfoKHR::default()
            .semaphore(self.signal)
            .handle_type(SIGNAL);
        // SAFETY: the signal was submitted above. Exporting it leaves the semaphore unsignalled for the next frame.
        let ready = unsafe { self.semaphore_fd.get_semaphore_fd(&info) }
            .context("cannot export the frame's fence")?;
        let image = &self.images[index];
        Ok(SharedFrame {
            width: size.0,
            height: size.1,
            bgra,
            memory: image.fd.clone(),
            size: image.size,
            memory_type: image.memory_type,
            // SAFETY: a new descriptor that belongs to us. -1 means the work is already done.
            ready: (ready >= 0).then(|| unsafe { OwnedFd::from_raw_fd(ready) }),
            lease: image.lease.clone(),
        })
    }

    unsafe fn record(&self, cmd: vk::CommandBuffer, source: vk::Image, target: vk::Image) {
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);
        let layers = vk::ImageSubresourceLayers::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .layer_count(1);
        let (width, height) = self.size;
        let region = vk::ImageCopy::default()
            .src_subresource(layers)
            .dst_subresource(layers)
            .extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            });
        let barrier = vk::ImageMemoryBarrier::default()
            .new_layout(vk::ImageLayout::GENERAL)
            .image(target)
            .subresource_range(range);
        // The old picture is not needed, so the ownership need not be taken back.
        let begin = barrier
            .old_layout(vk::ImageLayout::UNDEFINED)
            .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED);
        let hand_over = barrier
            .old_layout(vk::ImageLayout::GENERAL)
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .src_queue_family_index(self.queue_family)
            .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL);
        unsafe {
            self.raw.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[begin],
            );
            self.raw.cmd_copy_image(
                cmd,
                source,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                target,
                vk::ImageLayout::GENERAL,
                &[region],
            );
            self.raw.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[hand_over],
            );
        }
    }

    fn create(&self, (width, height): (u32, u32), bgra: bool) -> anyhow::Result<SharedImage> {
        let format = if bgra {
            vk::Format::B8G8R8A8_UNORM
        } else {
            vk::Format::R8G8B8A8_UNORM
        };
        let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(MEMORY);
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
            .push_next(&mut external);
        // SAFETY: the objects are destroyed below if a later step fails, and by `Self::clear` otherwise.
        unsafe {
            let image = self.raw.create_image(&info, None)?;
            let needs = self.raw.get_image_memory_requirements(image);
            // Prefer the GPU's own memory. The lowest type is the best one of a kind.
            let types = match needs.memory_type_bits & self.local_memory {
                0 => needs.memory_type_bits,
                local => local,
            };
            let memory_type = types.trailing_zeros();
            let mut export = vk::ExportMemoryAllocateInfo::default().handle_types(MEMORY);
            let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
            let info = vk::MemoryAllocateInfo::default()
                .allocation_size(needs.size)
                .memory_type_index(memory_type)
                .push_next(&mut export)
                .push_next(&mut dedicated);
            let memory = match self.raw.allocate_memory(&info, None) {
                Ok(memory) => memory,
                Err(error) => {
                    self.raw.destroy_image(image, None);
                    return Err(error).context("cannot allocate a shared frame");
                }
            };
            let info = vk::MemoryGetFdInfoKHR::default()
                .memory(memory)
                .handle_type(MEMORY);
            let fd = (self.raw.bind_image_memory(image, memory, 0))
                .and_then(|()| self.memory_fd.get_memory_fd(&info));
            match fd {
                Ok(fd) => Ok(SharedImage {
                    image,
                    memory,
                    fd: Arc::new(OwnedFd::from_raw_fd(fd)),
                    size: needs.size,
                    memory_type,
                    lease: Arc::new(()),
                }),
                Err(error) => {
                    self.raw.destroy_image(image, None);
                    self.raw.free_memory(memory, None);
                    Err(error).context("cannot export a shared frame")
                }
            }
        }
    }

    /// Waits for the last copy and destroys the images. The receiver keeps its own reference to the memory. Returns whether
    /// the GPU is done with them (they are leaked if not).
    fn clear(&mut self) -> bool {
        let images = std::mem::take(&mut self.images);
        if let Some(last) = self.last.take()
            && let Err(error) = self.device.poll(wgpu::PollType::Wait {
                submission_index: Some(last),
                timeout: Some(Duration::from_secs(1)),
            })
        {
            log::warn!("Shared frames are leaked: {error}");
            return false;
        }
        for image in images {
            // SAFETY: no submitted work uses them any more.
            unsafe {
                self.raw.destroy_image(image.image, None);
                self.raw.free_memory(image.memory, None);
            }
        }
        true
    }
}

impl Drop for SharedImages {
    fn drop(&mut self) {
        if self.clear() {
            // SAFETY: the last submission that signals it is done.
            unsafe { self.raw.destroy_semaphore(self.signal, None) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WgpuHeadlessRenderer;
    use gpui::{DevicePixels, Scene, Size};

    fn gpu_id(context: &WgpuContext) -> Option<[u8; 32]> {
        let mut ids = vk::PhysicalDeviceIDProperties::default();
        // SAFETY: the raw handles are only used while the guard lives.
        unsafe {
            let hal = context.device.as_hal::<Vulkan>()?;
            let mut props = vk::PhysicalDeviceProperties2::default().push_next(&mut ids);
            hal.shared_instance()
                .raw_instance()
                .get_physical_device_properties2(hal.raw_physical_device(), &mut props);
        }
        [ids.device_uuid, ids.driver_uuid].concat().try_into().ok()
    }

    /// An image is written again only once the receiver has returned it, and a new size gets new images.
    #[test]
    fn images_are_reused_once_returned() -> anyhow::Result<()> {
        let (context, _) = WgpuContext::new_headless()?;
        let gpu = gpu_id(&context).context("this test needs Vulkan")?;
        let size = |width, height| Size {
            width: DevicePixels(width),
            height: DevicePixels(height),
        };
        let mut renderer = WgpuHeadlessRenderer::new_transparent()?;
        let mut scene = Scene::default();
        scene.finish();
        assert!(
            renderer
                .render_and_share(&scene, size(64, 32), [0xff; 32])
                .is_err(),
            "another GPU"
        );
        let first = renderer.render_and_share(&scene, size(64, 32), gpu)?;
        let second = renderer.render_and_share(&scene, size(64, 32), gpu)?;
        assert_eq!((second.width, second.height), (64, 32));
        assert!(!Arc::ptr_eq(&first.memory, &second.memory), "still in use");
        let returned = second.memory.clone();
        drop(second);
        let third = renderer.render_and_share(&scene, size(64, 32), gpu)?;
        assert!(Arc::ptr_eq(&third.memory, &returned), "reused");
        let resized = renderer.render_and_share(&scene, size(40, 40), gpu)?;
        assert_eq!((resized.width, resized.height), (40, 40));
        drop(renderer);
        assert_eq!(
            Arc::strong_count(&first.memory),
            1,
            "the renderer let go of it"
        );
        Ok(())
    }
}
