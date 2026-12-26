//! オーバーレイの画像を Vulkan のイメージで SteamVR へ転送する（Linux）。

use std::collections::HashMap;
use std::ffi::{c_char, c_void};
use std::sync::Arc;

use ash::vk::{self, Handle};

use super::{check, f, sys};
use crate::gpu::{self, Gpu, vk_err};
use crate::{ExternalImage, ImportFormats, VrError};

/// オーバーレイ1枚あたりのイメージ数。コンポジターが読み取り中のイメージへの書き込みを避けるため順番に使用する。
// ponytail: 3枚あれば足りる想定。画像がちらつく・崩れるなら増やすか、転送したイメージの使用完了を待つ。
const RING: usize = 3;

struct Textures {
    width: u32,
    height: u32,
    images: Vec<gpu::Image>,
    next: usize,
}

pub(super) struct Pictures {
    textures: HashMap<u64, Textures>,
    gpu: Gpu,
}

impl Pictures {
    pub(super) fn new(
        system: &sys::VR_IVRSystem_FnTable,
        compositor: &sys::VR_IVRCompositor_FnTable,
    ) -> Result<Self, VrError> {
        Ok(Self {
            textures: HashMap::new(),
            gpu: create_gpu(system, compositor)?,
        })
    }

    /// 最後に転送した画像の大きさ。
    pub(super) fn size(&self, id: u64) -> Option<(u32, u32)> {
        self.textures.get(&id).map(|t| (t.width, t.height))
    }

    pub(super) fn import_formats(&self) -> Option<ImportFormats> {
        self.gpu.import_formats()
    }

    pub(super) fn collect(&mut self) {
        self.gpu.collect();
    }

    /// 破棄したオーバーレイの画像を解放する。
    pub(super) fn remove(&mut self, id: u64) {
        if let Some(old) = self.textures.remove(&id) {
            old.images
                .into_iter()
                .for_each(|image| self.gpu.retire(image));
        }
    }

    /// すべての画像を、GPU が使い終えるのを待って破棄する。
    pub(super) fn clear(&mut self) {
        self.gpu.wait_idle();
        for (_, old) in self.textures.drain() {
            for image in old.images {
                self.gpu.destroy_image(image);
            }
        }
    }

    pub(super) fn submit(
        &mut self,
        overlay: &sys::VR_IVROverlay_FnTable,
        id: u64,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), VrError> {
        self.submit_with(overlay, id, width, height, |gpu, image| {
            gpu.upload(
                image,
                width,
                height,
                rgba,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            )
        })
    }

    pub(super) fn submit_external(
        &mut self,
        overlay: &sys::VR_IVROverlay_FnTable,
        id: u64,
        image: &Arc<ExternalImage>,
    ) -> Result<(), VrError> {
        self.submit_with(overlay, id, image.width(), image.height(), |gpu, target| {
            gpu.convert(target, image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
        })
    }

    /// `write` がリングの次のイメージを書き、そのイメージをオーバーレイのテクスチャーにする。
    fn submit_with(
        &mut self,
        overlay: &sys::VR_IVROverlay_FnTable,
        id: u64,
        width: u32,
        height: u32,
        write: impl FnOnce(&mut Gpu, vk::Image) -> Result<(), VrError>,
    ) -> Result<(), VrError> {
        let mut replacement = if self
            .textures
            .get(&id)
            .is_none_or(|t| (t.width, t.height) != (width, height))
        {
            let usage = vk::ImageUsageFlags::TRANSFER_DST
                | vk::ImageUsageFlags::TRANSFER_SRC
                | vk::ImageUsageFlags::SAMPLED;
            let images = create_ring(
                || self.gpu.create_image(width, height, usage),
                |image| self.gpu.destroy_image(image),
            )?;
            Some(Textures {
                width,
                height,
                images,
                next: 0,
            })
        } else {
            None
        };
        let t = replacement
            .as_mut()
            .unwrap_or_else(|| self.textures.get_mut(&id).unwrap());
        let image = t.images[t.next].image;
        t.next = (t.next + 1) % RING;
        // SteamVR は Vulkan のテクスチャーを `TRANSFER_SRC_OPTIMAL` で受け取る。
        let result = (|| {
            write(&mut self.gpu, image)?;
            let g = &self.gpu;
            let mut data = sys::VRVulkanTextureData_t {
                m_nImage: image.as_raw(),
                m_pDevice: g.device.handle().as_raw() as *mut _,
                m_pPhysicalDevice: g.physical.as_raw() as *mut _,
                m_pInstance: g.instance.handle().as_raw() as *mut _,
                m_pQueue: g.queue.as_raw() as *mut _,
                m_nQueueFamilyIndex: g.queue_family,
                m_nWidth: width,
                m_nHeight: height,
                m_nFormat: gpu::FORMAT.as_raw() as u32,
                m_nSampleCount: 1,
            };
            let mut texture = sys::Texture_t {
                handle: &mut data as *mut _ as *mut c_void,
                eType: sys::ETextureType_TextureType_Vulkan,
                eColorSpace: sys::EColorSpace_ColorSpace_Auto,
            };
            check("SetOverlayTexture", unsafe {
                f(overlay.SetOverlayTexture)(id, &mut texture)
            })
        })();
        if let Some(new) = replacement {
            if result.is_ok() {
                if let Some(old) = self.textures.insert(id, new) {
                    old.images
                        .into_iter()
                        .for_each(|image| self.gpu.retire(image));
                }
            } else {
                self.gpu.wait_idle();
                for image in new.images {
                    self.gpu.destroy_image(image);
                }
            }
        }
        result
    }
}

/// SteamVR が要求する拡張を有効にし、HMD が接続されている GPU で Vulkan デバイスを作成する。
fn create_gpu(
    system: &sys::VR_IVRSystem_FnTable,
    compositor: &sys::VR_IVRCompositor_FnTable,
) -> Result<Gpu, VrError> {
    let entry = gpu::entry()?;
    let mut buf = [0 as c_char; 4096];
    unsafe {
        f(compositor.GetVulkanInstanceExtensionsRequired)(buf.as_mut_ptr(), buf.len() as u32)
    };
    let instance = gpu::create_instance(
        &entry,
        &gpu::extension_names(&gpu::c_buf_to_string(&buf)),
        |info| {
            unsafe { entry.create_instance(info, None) }
                .map(|i| i.handle())
                .map_err(vk_err("vkCreateInstance"))
        },
    )?;
    let mut physical = 0u64;
    unsafe {
        f(system.GetOutputDevice)(
            &mut physical,
            sys::ETextureType_TextureType_Vulkan,
            instance.handle().as_raw() as *mut sys::VkInstance_T,
        )
    };
    let physical = match physical {
        // 不明の場合は最初の GPU を使用する。
        0 => *unsafe { instance.enumerate_physical_devices() }
            .map_err(vk_err("vkEnumeratePhysicalDevices"))?
            .first()
            .ok_or_else(|| VrError::Runtime("Vulkan: no GPU".into()))?,
        raw => vk::PhysicalDevice::from_raw(raw),
    };
    unsafe {
        f(compositor.GetVulkanDeviceExtensionsRequired)(
            physical.as_raw() as *mut sys::VkPhysicalDevice_T,
            buf.as_mut_ptr(),
            buf.len() as u32,
        )
    };
    let extensions = gpu::extension_names(&gpu::c_buf_to_string(&buf));
    gpu::create_device(entry, instance, physical, &extensions, |instance, info| {
        unsafe { instance.create_device(physical, info, None) }
            .map(|d| d.handle())
            .map_err(vk_err("vkCreateDevice"))
    })
}

fn create_ring<T, E>(
    mut create: impl FnMut() -> Result<T, E>,
    mut destroy: impl FnMut(T),
) -> Result<Vec<T>, E> {
    let mut images = Vec::with_capacity(RING);
    for _ in 0..RING {
        match create() {
            Ok(image) => images.push(image),
            Err(e) => {
                for image in images {
                    destroy(image);
                }
                return Err(e);
            }
        }
    }
    Ok(images)
}

#[cfg(test)]
mod tests {
    use super::{RING, create_ring};

    #[test]
    fn failed_ring_creation_releases_earlier_images() {
        let mut next = 0;
        let mut destroyed = Vec::new();
        let result = create_ring(
            || {
                next += 1;
                (next < RING).then_some(next).ok_or("out of memory")
            },
            |image| destroyed.push(image),
        );
        assert_eq!(result, Err("out of memory"));
        assert_eq!(destroyed, (1..RING).collect::<Vec<_>>());
    }
}
