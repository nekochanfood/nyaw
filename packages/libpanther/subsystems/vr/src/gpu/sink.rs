//! ランタイムの代わりに、この PC の GPU で画像を受け取る（[`crate::mock::MockBackend::gpu`]）。

use std::collections::HashMap;

use ash::vk;

use super::{Gpu, Image, create_device, create_instance, entry, vk_err};
use crate::{ExternalImage, ImportFormats, VrError};

const LAYOUT: vk::ImageLayout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;

pub struct GpuSink {
    gpu: Gpu,
    /// 大きさごとの書き先。
    targets: HashMap<(u32, u32), Image>,
    /// 最後に書いた大きさ。
    last: (u32, u32),
}

// SAFETY: ポインターの指す先（ステージングバッファー）はこの値だけが使い、`&mut self` を通してしか触らない。
unsafe impl Send for GpuSink {}

impl std::fmt::Debug for GpuSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GpuSink")
    }
}

impl GpuSink {
    pub fn new() -> Result<Self, VrError> {
        let entry = entry()?;
        let instance = create_instance(&entry, &[], |info| {
            unsafe { entry.create_instance(info, None) }
                .map(|i| i.handle())
                .map_err(vk_err("vkCreateInstance"))
        })?;
        let physical = unsafe { instance.enumerate_physical_devices() }
            .map_err(vk_err("vkEnumeratePhysicalDevices"))?
            .first()
            .copied()
            .ok_or_else(|| VrError::Runtime("Vulkan: no GPU".into()))?;
        let gpu = create_device(entry, instance, physical, &[], |instance, info| {
            unsafe { instance.create_device(physical, info, None) }
                .map(|d| d.handle())
                .map_err(vk_err("vkCreateDevice"))
        })?;
        Ok(Self {
            gpu,
            targets: HashMap::new(),
            last: (0, 0),
        })
    }

    pub fn formats(&self) -> Option<ImportFormats> {
        self.gpu.import_formats()
    }

    fn target(&mut self, width: u32, height: u32) -> Result<vk::Image, VrError> {
        if let Some(image) = self.targets.get(&(width, height)) {
            return Ok(image.image);
        }
        let usage = vk::ImageUsageFlags::TRANSFER_SRC
            | vk::ImageUsageFlags::TRANSFER_DST
            | vk::ImageUsageFlags::SAMPLED;
        let new = self.gpu.create_image(width, height, usage)?;
        Ok(self.targets.entry((width, height)).or_insert(new).image)
    }

    /// ランタイムへ転送するときと同じく、ピクセルを GPU へ書き込む（完了は待たない）。
    pub fn upload(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<(), VrError> {
        let target = self.target(width, height)?;
        self.gpu.upload(target, width, height, rgba, LAYOUT)?;
        self.last = (width, height);
        Ok(())
    }

    /// ランタイムへ送るときと同じく、外部の画像を取り込む（完了は待たない）。
    pub fn import(&mut self, image: &std::sync::Arc<ExternalImage>) -> Result<(), VrError> {
        let target = self.target(image.width(), image.height())?;
        self.gpu.convert(target, image, LAYOUT)?;
        self.last = (image.width(), image.height());
        Ok(())
    }

    /// 最後に受け取った画像の RGBA。
    pub fn read(&mut self) -> Result<Vec<u8>, VrError> {
        let (width, height) = self.last;
        match self.targets.get(&self.last) {
            Some(image) => self.gpu.download(image.image, width, height, LAYOUT),
            None => Ok(Vec::new()),
        }
    }
}

impl Drop for GpuSink {
    fn drop(&mut self) {
        self.gpu.wait_idle();
        for (_, image) in self.targets.drain() {
            self.gpu.destroy_image(image);
        }
    }
}
