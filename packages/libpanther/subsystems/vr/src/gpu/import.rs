//! 外部の画像（DMA-BUF・共有メモリー・別のデバイスが描画した画像）をこの GPU へ取り込み、オーバーレイのイメージへ RGBA で書き写す。
//! GPU にある画像は `VkImage` として、共有メモリーはテクセルバッファーとして CPU を介さずに読み、全面を覆う三角形1枚の描画で
//! 並びを揃える（透明度の無い形式は不透明にする）。書き先はオーバーレイのイメージの UNORM ビュー（値をそのまま写す）。

#[cfg(target_os = "linux")]
use std::os::{
    fd::{AsRawFd, FromRawFd, IntoRawFd},
    unix::fs::MetadataExt,
};
use std::{
    ffi::{CStr, CString, c_void},
    sync::Arc,
    time::{Duration, Instant},
};

use ash::{ext, khr, vk};

use super::{Gpu, Retired, SLOTS, vk_err};
use crate::{ExternalImage, ImportFormats, Memory, PixelFormat, VrError};

// SPIR-V は shaders/ の GLSL から `glslc -O --target-env=vulkan1.1 <file> -o <file>.spv` で生成する。
const VERTEX: &[u8] = include_bytes!("shaders/fullscreen.vert.spv");
const IMAGE: &[u8] = include_bytes!("shaders/image.frag.spv");
const BUFFER: &[u8] = include_bytes!("shaders/buffer.frag.spv");

/// DMA-BUF の取り込みに要る拡張（すべて揃ったときだけ有効にする）。
const DMABUF: [&CStr; 5] = [
    khr::external_memory_fd::NAME,
    ext::external_memory_dma_buf::NAME,
    ext::image_drm_format_modifier::NAME,
    khr::image_format_list::NAME,
    ext::queue_family_foreign::NAME,
];
const HOST: &CStr = ext::external_memory_host::NAME;
/// D3D11 の共有テクスチャーの取り込みに要る拡張。
const D3D11: [&CStr; 2] = [
    khr::external_memory_win32::NAME,
    khr::win32_keyed_mutex::NAME,
];

/// 別の Vulkan デバイスが描画した画像（[`Memory::OpaqueFd`]）の取り込みに要る拡張。
const OPAQUE: [&CStr; 2] = [
    khr::external_memory_fd::NAME,
    khr::external_semaphore_fd::NAME,
];

/// この GPU で使える取り込みの拡張。
pub(super) fn extensions(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
) -> Vec<&'static CStr> {
    let available =
        unsafe { instance.enumerate_device_extension_properties(physical) }.unwrap_or_default();
    let has = |name: &CStr| {
        available
            .iter()
            .any(|e| e.extension_name_as_c_str() == Ok(name))
    };
    let mut wanted = Vec::new();
    let dmabuf = DMABUF.iter().all(|n| has(n));
    if dmabuf {
        wanted.extend(DMABUF);
    }
    if cfg!(target_os = "linux") && OPAQUE.iter().all(|n| has(n)) {
        // メモリーの拡張は DMA-BUF の取り込みも使う（同じ名前を2度は渡せない）。
        wanted.extend(OPAQUE.iter().filter(|n| !(dmabuf && DMABUF.contains(n))));
    }
    if has(HOST) {
        wanted.push(HOST);
    }
    if D3D11.iter().all(|n| has(n)) {
        wanted.extend(D3D11);
    }
    wanted
}

/// 取り込む画像を読むときの Vulkan の形式（`bgr` は B と R の並びをイメージの形式で解釈させる）。
fn vk_format(format: PixelFormat) -> vk::Format {
    if format.bgr() {
        vk::Format::B8G8R8A8_UNORM
    } else {
        vk::Format::R8G8B8A8_UNORM
    }
}

/// シェーダーへ渡す値（`shaders/*.frag` の `Params`）。
#[repr(C)]
#[derive(Clone, Copy)]
struct Params {
    opaque: u32,
    bgr: u32,
    /// 共有メモリーの行あたりのピクセル数と、先頭のピクセルの位置（テクセル単位）。
    stride: u32,
    offset: u32,
}

/// 読み元の種類（パイプラインとデスクリプタの添字）。
const KIND_IMAGE: usize = 0;
const KIND_BUFFER: usize = 1;

pub(crate) struct Importer {
    pub formats: ImportFormats,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fd: Option<khr::external_memory_fd::Device>,
    /// 書いた側の完了シグナルを受け取る（[`Memory::OpaqueFd`]）。
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    semaphore_fd: Option<khr::external_semaphore_fd::Device>,
    host: Option<ext::external_memory_host::Device>,
    #[cfg(windows)]
    win32: Option<khr::external_memory_win32::Device>,
    max_texels: u32,
    sampler: vk::Sampler,
    set_layouts: [vk::DescriptorSetLayout; 2],
    layouts: [vk::PipelineLayout; 2],
    pipelines: [vk::Pipeline; 2],
    render_pass: vk::RenderPass,
    pool: vk::DescriptorPool,
    /// 転送のスロットごとの、読み元の種類ごとのデスクリプタセット（スロットの完了を待ってから書き換える）。
    sets: Vec<[vk::DescriptorSet; 2]>,
}

/// GPU が読み終えるまで残す、1回の取り込みの資源。
pub(crate) struct Transient {
    /// 再利用しない読み元（共有メモリー）か、再利用しなくなった読み元（[`Cached`]）。
    source: Option<(Source, vk::DeviceMemory)>,
    target: vk::ImageView,
    framebuffer: vk::Framebuffer,
    /// 書いた側の完了シグナルを受け取ったセマフォ。
    wait: Option<vk::Semaphore>,
    /// 書き込み元へ返すのは、GPU が読み終えてから。
    _image: Option<Arc<ExternalImage>>,
}

/// 取り込んだ画像を引く値。DMA-BUF では、同じバッファーは同じ inode を持ち、取り込んでいる間は別のバッファーに使われない。
/// 別のデバイスが描画した画像では、`ino` がハンドルか fd の値である（[`Cached`] が持つ間は、別の画像に使われない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
struct Key {
    dev: u64,
    ino: u64,
    modifier: u64,
    offset: u32,
    stride: u32,
    width: u32,
    height: u32,
    format: PixelFormat,
}

/// 別のデバイスが描画した画像の、メモリーのハンドル。
#[cfg(windows)]
type Handle = std::os::windows::io::OwnedHandle;
#[cfg(target_os = "linux")]
type Handle = std::os::fd::OwnedFd;

/// 再利用する取り込み。表示サーバーと UI の描画は少数のバッファーを順に使うため、取り込みは1回で済む
/// （毎回取り込むと1920×1080で約 0.7ms かかっていた）。
pub(crate) struct Cached {
    key: Key,
    source: Source,
    memory: vk::DeviceMemory,
    used: Instant,
    /// 引く値にしたハンドルを、再利用する間は閉じさせない。
    #[cfg(any(target_os = "linux", windows))]
    handle: Option<Arc<Handle>>,
}

impl Cached {
    /// もう使われないとみなして解放するか。別のデバイスが描画した画像は、書き込み元が破棄したか（閉じたパネルや、大きさが変わる前のもの）で
    /// 分かるので、間が空いただけでは解放しない（ミラーリングの予備テクスチャーを、使うたびに取り込み直していた）。
    fn expired(&self, now: Instant) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        if let Some(handle) = &self.handle {
            return Arc::strong_count(handle) == 1;
        }
        now.duration_since(self.used) > UNUSED
    }
}

/// 再利用する取り込みの上限と、使われなくなってから解放するまでの時間（別のデバイスが描画した画像を除く。[`Cached::expired`]）。
const CACHE: usize = 64;
const UNUSED: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
enum Source {
    #[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
    Image(vk::Image, vk::ImageView),
    Buffer(vk::Buffer, vk::BufferView),
}

impl Importer {
    /// 有効にした拡張 `enabled` から取り込みの手段を用意する。どちらの手段も無ければ `None`。
    pub fn new(
        instance: &ash::Instance,
        physical: vk::PhysicalDevice,
        device: &ash::Device,
        enabled: &[CString],
    ) -> Result<Option<Self>, VrError> {
        let on = |name: &CStr| enabled.iter().any(|e| e.as_c_str() == name);
        let dmabuf = DMABUF.iter().all(|n| on(n));
        let host = on(HOST);
        let d3d11 = D3D11.iter().all(|n| on(n));
        let opaque = cfg!(target_os = "linux")
            && OPAQUE.iter().all(|n| on(n))
            && shares_opaque_fd(instance, physical);
        if !dmabuf && !host && !d3d11 && !opaque {
            return Ok(None);
        }
        let mut host_props = vk::PhysicalDeviceExternalMemoryHostPropertiesEXT::default();
        let mut ids = vk::PhysicalDeviceIDProperties::default();
        let mut props = vk::PhysicalDeviceProperties2::default().push_next(&mut ids);
        if host {
            props = props.push_next(&mut host_props);
        }
        unsafe { instance.get_physical_device_properties2(physical, &mut props) };
        let max_texels = props.properties.limits.max_texel_buffer_elements;
        let host_alignment =
            host.then_some(host_props.min_imported_host_pointer_alignment as usize);
        let dmabuf_formats = if dmabuf {
            PixelFormat::ALL
                .into_iter()
                .map(|f| (f, modifiers(instance, physical, vk_format(f))))
                .filter(|(_, m)| !m.is_empty())
                .collect()
        } else {
            Vec::new()
        };
        #[cfg(windows)]
        let gpu = (d3d11 && ids.device_luid_valid == vk::TRUE).then_some(ids.device_luid);
        #[cfg(not(windows))]
        let gpu = opaque.then(|| {
            let mut id = [0; 32];
            id[..16].copy_from_slice(&ids.device_uuid);
            id[16..].copy_from_slice(&ids.driver_uuid);
            id
        });
        let formats = ImportFormats {
            dmabuf: dmabuf_formats,
            host_alignment,
            gpu,
        };
        let mut importer = Self {
            formats,
            fd: dmabuf.then(|| khr::external_memory_fd::Device::new(instance, device)),
            semaphore_fd: opaque.then(|| khr::external_semaphore_fd::Device::new(instance, device)),
            host: host.then(|| ext::external_memory_host::Device::new(instance, device)),
            #[cfg(windows)]
            win32: d3d11.then(|| khr::external_memory_win32::Device::new(instance, device)),
            max_texels,
            sampler: vk::Sampler::null(),
            set_layouts: [vk::DescriptorSetLayout::null(); 2],
            layouts: [vk::PipelineLayout::null(); 2],
            pipelines: [vk::Pipeline::null(); 2],
            render_pass: vk::RenderPass::null(),
            pool: vk::DescriptorPool::null(),
            sets: Vec::new(),
        };
        if let Err(e) = importer.create(device) {
            importer.destroy(device);
            return Err(e);
        }
        Ok(Some(importer))
    }

    fn create(&mut self, device: &ash::Device) -> Result<(), VrError> {
        unsafe {
            self.sampler = device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk::Filter::NEAREST)
                        .min_filter(vk::Filter::NEAREST)
                        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                    None,
                )
                .map_err(vk_err("vkCreateSampler"))?;
            for (kind, ty) in [
                (KIND_IMAGE, vk::DescriptorType::COMBINED_IMAGE_SAMPLER),
                (KIND_BUFFER, vk::DescriptorType::UNIFORM_TEXEL_BUFFER),
            ] {
                let binding = [vk::DescriptorSetLayoutBinding::default()
                    .binding(0)
                    .descriptor_type(ty)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
                self.set_layouts[kind] = device
                    .create_descriptor_set_layout(
                        &vk::DescriptorSetLayoutCreateInfo::default().bindings(&binding),
                        None,
                    )
                    .map_err(vk_err("vkCreateDescriptorSetLayout"))?;
                let push = [vk::PushConstantRange::default()
                    .stage_flags(vk::ShaderStageFlags::FRAGMENT)
                    .size(size_of::<Params>() as u32)];
                let sets = [self.set_layouts[kind]];
                self.layouts[kind] = device
                    .create_pipeline_layout(
                        &vk::PipelineLayoutCreateInfo::default()
                            .set_layouts(&sets)
                            .push_constant_ranges(&push),
                        None,
                    )
                    .map_err(vk_err("vkCreatePipelineLayout"))?;
            }
            let attachment = [vk::AttachmentDescription::default()
                .format(vk::Format::R8G8B8A8_UNORM)
                .samples(vk::SampleCountFlags::TYPE_1)
                .load_op(vk::AttachmentLoadOp::DONT_CARE)
                .store_op(vk::AttachmentStoreOp::STORE)
                .initial_layout(vk::ImageLayout::UNDEFINED)
                .final_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)];
            let color = [vk::AttachmentReference::default()
                .attachment(0)
                .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)];
            let subpass = [vk::SubpassDescription::default()
                .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
                .color_attachments(&color)];
            let dependency = [vk::SubpassDependency::default()
                .src_subpass(vk::SUBPASS_EXTERNAL)
                .dst_subpass(0)
                .src_stage_mask(vk::PipelineStageFlags::ALL_COMMANDS)
                .dst_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)
                .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)];
            self.render_pass = device
                .create_render_pass(
                    &vk::RenderPassCreateInfo::default()
                        .attachments(&attachment)
                        .subpasses(&subpass)
                        .dependencies(&dependency),
                    None,
                )
                .map_err(vk_err("vkCreateRenderPass"))?;
            let module = |code: &[u8]| {
                let words: Vec<u32> = code
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|w| u32::from_le_bytes(*w))
                    .collect();
                device
                    .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None)
                    .map_err(vk_err("vkCreateShaderModule"))
            };
            let vertex = module(VERTEX)?;
            let mut fragments = Vec::new();
            let result = (|| {
                for (kind, code) in [IMAGE, BUFFER].into_iter().enumerate() {
                    let fragment = module(code)?;
                    fragments.push(fragment);
                    self.pipelines[kind] = self.pipeline(device, vertex, fragment, kind)?;
                }
                Ok::<_, VrError>(())
            })();
            device.destroy_shader_module(vertex, None);
            for fragment in fragments {
                device.destroy_shader_module(fragment, None);
            }
            result?;
            let sizes = [
                vk::DescriptorPoolSize::default()
                    .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .descriptor_count(SLOTS as u32),
                vk::DescriptorPoolSize::default()
                    .ty(vk::DescriptorType::UNIFORM_TEXEL_BUFFER)
                    .descriptor_count(SLOTS as u32),
            ];
            self.pool = device
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .max_sets(2 * SLOTS as u32)
                        .pool_sizes(&sizes),
                    None,
                )
                .map_err(vk_err("vkCreateDescriptorPool"))?;
            for _ in 0..SLOTS {
                let sets = device
                    .allocate_descriptor_sets(
                        &vk::DescriptorSetAllocateInfo::default()
                            .descriptor_pool(self.pool)
                            .set_layouts(&self.set_layouts),
                    )
                    .map_err(vk_err("vkAllocateDescriptorSets"))?;
                self.sets.push([sets[0], sets[1]]);
            }
        }
        Ok(())
    }

    fn pipeline(
        &self,
        device: &ash::Device,
        vertex: vk::ShaderModule,
        fragment: vk::ShaderModule,
        kind: usize,
    ) -> Result<vk::Pipeline, VrError> {
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(vertex)
                .name(c"main"),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(fragment)
                .name(c"main"),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let blend_attachment = [vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachment);
        let dynamic = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic);
        let info = [vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&multisample)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(self.layouts[kind])
            .render_pass(self.render_pass)];
        unsafe { device.create_graphics_pipelines(vk::PipelineCache::null(), &info, None) }
            .map(|p| p[0])
            .map_err(|(_, e)| vk_err("vkCreateGraphicsPipelines")(e))
    }

    pub fn destroy(&self, device: &ash::Device) {
        unsafe {
            for pipeline in self.pipelines {
                device.destroy_pipeline(pipeline, None);
            }
            for layout in self.layouts {
                device.destroy_pipeline_layout(layout, None);
            }
            for layout in self.set_layouts {
                device.destroy_descriptor_set_layout(layout, None);
            }
            device.destroy_descriptor_pool(self.pool, None);
            device.destroy_render_pass(self.render_pass, None);
            device.destroy_sampler(self.sampler, None);
        }
    }
}

/// 別の Vulkan デバイスと、画像のメモリーと、描画完了シグナルを受け渡せるか。同じ GPU の同じドライバーなので、渡す側の可否も
/// ここで分かる。
// ponytail: シグナルは `SYNC_FD` だけ。持たないドライバーはリードバックする。必要になれば `OPAQUE_FD` のセマフォを足す。
fn shares_opaque_fd(instance: &ash::Instance, physical: vk::PhysicalDevice) -> bool {
    let signal = vk::PhysicalDeviceExternalSemaphoreInfo::default()
        .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD);
    let mut signals = vk::ExternalSemaphoreProperties::default();
    unsafe {
        instance.get_physical_device_external_semaphore_properties(physical, &signal, &mut signals)
    };
    let both = vk::ExternalSemaphoreFeatureFlags::EXPORTABLE
        | vk::ExternalSemaphoreFeatureFlags::IMPORTABLE;
    let picture = |format: PixelFormat| {
        let mut external = vk::PhysicalDeviceExternalImageFormatInfo::default()
            .handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
        let info = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(vk_format(format))
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(OPAQUE_USAGE)
            .push_next(&mut external);
        let mut found = vk::ExternalImageFormatProperties::default();
        let mut props = vk::ImageFormatProperties2::default().push_next(&mut found);
        let known = unsafe {
            instance.get_physical_device_image_format_properties2(physical, &info, &mut props)
        };
        let both =
            vk::ExternalMemoryFeatureFlags::EXPORTABLE | vk::ExternalMemoryFeatureFlags::IMPORTABLE;
        known.is_ok() && (found.external_memory_properties.external_memory_features).contains(both)
    };
    signals.external_semaphore_features.contains(both)
        && [PixelFormat::Rgba, PixelFormat::Bgra]
            .into_iter()
            .all(picture)
}

/// [`Memory::OpaqueFd`] のイメージの用途。書く側と読む側で同じにする。
const OPAQUE_USAGE: vk::ImageUsageFlags = vk::ImageUsageFlags::from_raw(
    vk::ImageUsageFlags::TRANSFER_DST.as_raw() | vk::ImageUsageFlags::SAMPLED.as_raw(),
);

/// `format` で取り込める DMA-BUF の修飾子（単一プレーンで、サンプリングでき、取り込めるもの）。
fn modifiers(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    format: vk::Format,
) -> Vec<u64> {
    let mut list = vk::DrmFormatModifierPropertiesListEXT::default();
    let mut props = vk::FormatProperties2::default().push_next(&mut list);
    unsafe { instance.get_physical_device_format_properties2(physical, format, &mut props) };
    let mut found = vec![
        vk::DrmFormatModifierPropertiesEXT::default();
        list.drm_format_modifier_count as usize
    ];
    let mut list = vk::DrmFormatModifierPropertiesListEXT::default()
        .drm_format_modifier_properties(&mut found);
    let mut props = vk::FormatProperties2::default().push_next(&mut list);
    unsafe { instance.get_physical_device_format_properties2(physical, format, &mut props) };
    found
        .iter()
        .filter(|m| {
            m.drm_format_modifier_plane_count == 1
                && m.drm_format_modifier_tiling_features
                    .contains(vk::FormatFeatureFlags::SAMPLED_IMAGE)
                && importable(instance, physical, format, m.drm_format_modifier)
        })
        .map(|m| m.drm_format_modifier)
        .collect()
}

fn importable(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    format: vk::Format,
    modifier: u64,
) -> bool {
    let mut modifier_info = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
        .drm_format_modifier(modifier)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    let mut external = vk::PhysicalDeviceExternalImageFormatInfo::default()
        .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let info = vk::PhysicalDeviceImageFormatInfo2::default()
        .format(format)
        .ty(vk::ImageType::TYPE_2D)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(vk::ImageUsageFlags::SAMPLED)
        .push_next(&mut external)
        .push_next(&mut modifier_info);
    let mut external_props = vk::ExternalImageFormatProperties::default();
    let mut props = vk::ImageFormatProperties2::default().push_next(&mut external_props);
    unsafe { instance.get_physical_device_image_format_properties2(physical, &info, &mut props) }
        .is_ok()
        && external_props
            .external_memory_properties
            .external_memory_features
            .contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE)
}

impl Gpu {
    /// 取り込める外部の画像（取り込みの拡張が無ければ `None`）。
    pub fn import_formats(&self) -> Option<ImportFormats> {
        self.import.as_ref().map(|i| i.formats.clone())
    }

    /// `image` を取り込み、`target`（[`Gpu::create_image`] の書き換え可能な形式のイメージか、可変形式の
    /// スワップチェーンのイメージ）の全体へ RGBA で書き写して `layout` にする。GPU の完了は待たず、読み終えるまで
    /// `image` を保持する。
    pub fn convert(
        &mut self,
        target: vk::Image,
        image: &Arc<ExternalImage>,
        layout: vk::ImageLayout,
    ) -> Result<(), VrError> {
        if self.import.is_none() {
            return Err(VrError::Runtime("Vulkan: no external memory import".into()));
        }
        self.collect();
        let (slot, cmd) = self.next_slot()?;
        let key = key(image);
        let cached = key.and_then(|k| self.cache.iter_mut().find(|c| c.key == k));
        let (source, memory, owned) = match cached {
            Some(c) => {
                c.used = Instant::now();
                (c.source, c.memory, None)
            }
            None => {
                let importer = self.import.as_ref().unwrap();
                let (source, memory) = self.import_source(importer, image)?;
                match key {
                    Some(key) => {
                        self.remember(Cached {
                            key,
                            source,
                            memory,
                            used: Instant::now(),
                            #[cfg(any(target_os = "linux", windows))]
                            handle: match image.memory() {
                                #[cfg(windows)]
                                Memory::D3d11(texture) => Some(texture.clone()),
                                #[cfg(target_os = "linux")]
                                Memory::OpaqueFd { fd, .. } => Some(fd.clone()),
                                _ => None,
                            },
                        });
                        (source, memory, None)
                    }
                    None => (source, memory, Some((source, memory))),
                }
            }
        };
        // 別のデバイスが描画した画像は、書いた側の GPU の仕事が終わるのを GPU の上で待つ。
        let wait = match self.ready(image) {
            Ok(wait) => wait,
            Err(e) => {
                if let Some((source, memory)) = owned {
                    self.destroy_source(source, memory);
                }
                return Err(e);
            }
        };
        #[cfg(windows)]
        let mutex = matches!(image.memory(), Memory::D3d11(_)).then_some(memory);
        #[cfg(not(windows))]
        let (mutex, _) = (None, memory);
        let importer = self.import.as_ref().unwrap();
        let transient = match self.record(importer, slot, cmd, target, image, &source, layout) {
            Ok((target, framebuffer)) => Transient {
                source: owned,
                target,
                framebuffer,
                wait,
                _image: Some(image.clone()),
            },
            Err(e) => {
                if let Some(wait) = wait {
                    unsafe { self.device.destroy_semaphore(wait, None) };
                }
                if let Some((source, memory)) = owned {
                    self.destroy_source(source, memory);
                }
                return Err(e);
            }
        };
        if let Err(e) = self.submit(slot, mutex, wait) {
            self.destroy_transient(transient);
            return Err(e);
        }
        self.retired
            .push((self.submitted, Retired::Import(transient)));
        Ok(())
    }

    /// 取り込みを再利用できるようにする。上限を超えたら最も古いものを解放する。
    fn remember(&mut self, cached: Cached) {
        if self.cache.len() >= CACHE
            && let Some(oldest) = self
                .cache
                .iter()
                .enumerate()
                .min_by_key(|(_, c)| c.used)
                .map(|(i, _)| i)
        {
            let old = self.cache.swap_remove(oldest);
            self.retire_cached(old);
        }
        self.cache.push(cached);
    }

    /// しばらく使われていない取り込み（止まったミラーリングや、再ネゴシエーションで破棄されたバッファー）と、書き込み元が破棄した
    /// 画像を解放する。
    pub(super) fn forget_unused(&mut self) {
        let now = Instant::now();
        let unused: Vec<Cached> = self.cache.extract_if(.., |c| c.expired(now)).collect();
        for cached in unused {
            self.retire_cached(cached);
        }
    }

    /// 送信中のコマンドが読み終えてから破棄する。
    fn retire_cached(&mut self, cached: Cached) {
        let transient = Transient {
            source: Some((cached.source, cached.memory)),
            target: vk::ImageView::null(),
            framebuffer: vk::Framebuffer::null(),
            wait: None,
            _image: None,
        };
        self.retired
            .push((self.submitted, Retired::Import(transient)));
    }

    /// 破棄時にすべての取り込みを解放する（GPU は待機済み）。
    pub(super) fn forget_all(&mut self) {
        for cached in std::mem::take(&mut self.cache) {
            self.destroy_source(cached.source, cached.memory);
        }
    }

    fn import_source(
        &self,
        importer: &Importer,
        image: &ExternalImage,
    ) -> Result<(Source, vk::DeviceMemory), VrError> {
        match image.memory() {
            #[cfg(target_os = "linux")]
            Memory::DmaBuf {
                fd,
                modifier,
                offset,
                stride,
            } => {
                let ext = importer
                    .fd
                    .as_ref()
                    .ok_or_else(|| VrError::Runtime("Vulkan: no DMA-BUF import".into()))?;
                self.import_dmabuf(ext, image, fd.as_raw_fd(), *modifier, *offset, *stride)
            }
            #[cfg(target_os = "linux")]
            Memory::OpaqueFd {
                fd,
                size,
                memory_type,
                ..
            } => {
                if importer.formats.gpu.is_none() {
                    return Err(VrError::Runtime("Vulkan: no OPAQUE_FD import".into()));
                }
                self.import_opaque(image, fd, *size, *memory_type)
            }
            Memory::Host(host) => {
                let ext = importer
                    .host
                    .as_ref()
                    .ok_or_else(|| VrError::Runtime("Vulkan: no host memory import".into()))?;
                let texels = host.len() / 4;
                if texels > importer.max_texels as usize
                    || host.offset() % 4 != 0
                    || host.stride() % 4 != 0
                {
                    return Err(VrError::Runtime(
                        "Vulkan: shared memory image is too large or misaligned".into(),
                    ));
                }
                self.import_host(ext, image.format(), host.ptr(), host.len())
            }
            #[cfg(windows)]
            Memory::D3d11(texture) => {
                let ext = importer
                    .win32
                    .as_ref()
                    .ok_or_else(|| VrError::Runtime("Vulkan: no D3D11 import".into()))?;
                self.import_d3d11(ext, image, texture)
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn import_dmabuf(
        &self,
        ext: &khr::external_memory_fd::Device,
        image: &ExternalImage,
        fd: i32,
        modifier: u64,
        offset: u32,
        stride: u32,
    ) -> Result<(Source, vk::DeviceMemory), VrError> {
        let d = &self.device;
        let format = vk_format(image.format());
        let planes = [vk::SubresourceLayout::default()
            .offset(offset.into())
            .row_pitch(stride.into())];
        let mut explicit = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
            .drm_format_modifier(modifier)
            .plane_layouts(&planes);
        let mut external = vk::ExternalMemoryImageCreateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: image.width(),
                height: image.height(),
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(vk::ImageUsageFlags::SAMPLED)
            .push_next(&mut external)
            .push_next(&mut explicit);
        let vk_image = unsafe { d.create_image(&info, None) }.map_err(vk_err("vkCreateImage"))?;
        let memory = (|| unsafe {
            let mut fd_props = vk::MemoryFdPropertiesKHR::default();
            ext.get_memory_fd_properties(
                vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT,
                fd,
                &mut fd_props,
            )
            .map_err(vk_err("vkGetMemoryFdPropertiesKHR"))?;
            let req = d.get_image_memory_requirements(vk_image);
            let bits = req.memory_type_bits & fd_props.memory_type_bits;
            let index = self.memory_type(bits, vk::MemoryPropertyFlags::empty())?;
            // 取り込みに成功すると Vulkan が fd を所有するので、複製を渡す。
            let owned = std::os::fd::BorrowedFd::borrow_raw(fd)
                .try_clone_to_owned()
                .map_err(|e| VrError::Runtime(format!("dup DMA-BUF: {e}")))?;
            let raw = owned.into_raw_fd();
            let mut import = vk::ImportMemoryFdInfoKHR::default()
                .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT)
                .fd(raw);
            let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(vk_image);
            let allocated = d.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(req.size)
                    .memory_type_index(index)
                    .push_next(&mut import)
                    .push_next(&mut dedicated),
                None,
            );
            allocated.map_err(|e| {
                drop(std::os::fd::OwnedFd::from_raw_fd(raw));
                vk_err("vkAllocateMemory (DMA-BUF)")(e)
            })
        })();
        self.imported_image(vk_image, format, memory)
    }

    /// 別の Vulkan デバイスが描画した画像を `VkImage` として開く。
    #[cfg(target_os = "linux")]
    fn import_opaque(
        &self,
        image: &ExternalImage,
        fd: &Handle,
        size: u64,
        memory_type: u32,
    ) -> Result<(Source, vk::DeviceMemory), VrError> {
        const KIND: vk::ExternalMemoryHandleTypeFlags =
            vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD;
        let d = &self.device;
        let format = vk_format(image.format());
        let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(KIND);
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: image.width(),
                height: image.height(),
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(OPAQUE_USAGE)
            .push_next(&mut external);
        let vk_image = unsafe { d.create_image(&info, None) }.map_err(vk_err("vkCreateImage"))?;
        // 取り込みに成功すると Vulkan が fd を所有するので、複製を渡す。
        let memory = (fd.try_clone())
            .map_err(|e| VrError::Runtime(format!("dup OPAQUE_FD: {e}")))
            .and_then(|fd| {
                let raw = fd.into_raw_fd();
                let mut import = vk::ImportMemoryFdInfoKHR::default()
                    .handle_type(KIND)
                    .fd(raw);
                let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(vk_image);
                let info = vk::MemoryAllocateInfo::default()
                    .allocation_size(size)
                    .memory_type_index(memory_type)
                    .push_next(&mut import)
                    .push_next(&mut dedicated);
                unsafe { d.allocate_memory(&info, None) }.map_err(|e| {
                    // SAFETY: 取り込みに失敗した fd は、こちらの所有のまま残る。
                    drop(unsafe { std::os::fd::OwnedFd::from_raw_fd(raw) });
                    vk_err("vkAllocateMemory (OPAQUE_FD)")(e)
                })
            });
        self.imported_image(vk_image, format, memory)
    }

    /// `image` を書いた側の、描画完了シグナルを受け取るセマフォ。待つものが無ければ `None`。
    #[cfg(target_os = "linux")]
    fn ready(&self, image: &ExternalImage) -> Result<Option<vk::Semaphore>, VrError> {
        let Memory::OpaqueFd {
            ready: Some(ready), ..
        } = image.memory()
        else {
            return Ok(None);
        };
        let ext = (self.import.as_ref())
            .and_then(|i| i.semaphore_fd.as_ref())
            .ok_or_else(|| VrError::Runtime("Vulkan: no SYNC_FD import".into()))?;
        // 同じ画像を送り直すことがあるので、複製を渡す（取り込みに成功すると Vulkan が fd を所有する）。
        let fd = ready
            .try_clone()
            .map_err(|e| VrError::Runtime(format!("dup SYNC_FD: {e}")))?;
        let info = vk::SemaphoreCreateInfo::default();
        let semaphore = unsafe { self.device.create_semaphore(&info, None) }
            .map_err(vk_err("vkCreateSemaphore"))?;
        let raw = fd.into_raw_fd();
        let import = vk::ImportSemaphoreFdInfoKHR::default()
            .semaphore(semaphore)
            .flags(vk::SemaphoreImportFlags::TEMPORARY)
            .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD)
            .fd(raw);
        if let Err(e) = unsafe { ext.import_semaphore_fd(&import) } {
            unsafe {
                // SAFETY: 取り込みに失敗した fd は、こちらの所有のまま残る。
                drop(std::os::fd::OwnedFd::from_raw_fd(raw));
                self.device.destroy_semaphore(semaphore, None);
            }
            return Err(vk_err("vkImportSemaphoreFdKHR")(e));
        }
        Ok(Some(semaphore))
    }

    /// 書いた側のシグナルは無い（Windows の共有テクスチャーは keyed mutex で待つ）。
    #[cfg(not(target_os = "linux"))]
    fn ready(&self, _: &ExternalImage) -> Result<Option<vk::Semaphore>, VrError> {
        Ok(None)
    }

    /// D3D11 の共有テクスチャーを `VkImage` として開く。
    #[cfg(windows)]
    fn import_d3d11(
        &self,
        ext: &khr::external_memory_win32::Device,
        image: &ExternalImage,
        texture: &std::os::windows::io::OwnedHandle,
    ) -> Result<(Source, vk::DeviceMemory), VrError> {
        const KIND: vk::ExternalMemoryHandleTypeFlags =
            vk::ExternalMemoryHandleTypeFlags::D3D11_TEXTURE;
        let d = &self.device;
        let format = vk_format(image.format());
        let handle = std::os::windows::io::AsRawHandle::as_raw_handle(texture) as isize;
        let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(KIND);
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: image.width(),
                height: image.height(),
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED)
            .push_next(&mut external);
        let vk_image = unsafe { d.create_image(&info, None) }.map_err(vk_err("vkCreateImage"))?;
        let memory = (|| unsafe {
            let mut props = vk::MemoryWin32HandlePropertiesKHR::default();
            ext.get_memory_win32_handle_properties(KIND, handle, &mut props)
                .map_err(vk_err("vkGetMemoryWin32HandlePropertiesKHR"))?;
            let req = d.get_image_memory_requirements(vk_image);
            let bits = req.memory_type_bits & props.memory_type_bits;
            let index = self.memory_type(bits, vk::MemoryPropertyFlags::empty())?;
            // NT ハンドルは取り込んでも Vulkan の所有にならない。
            let mut import = vk::ImportMemoryWin32HandleInfoKHR::default()
                .handle_type(KIND)
                .handle(handle);
            let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(vk_image);
            d.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(req.size)
                    .memory_type_index(index)
                    .push_next(&mut import)
                    .push_next(&mut dedicated),
                None,
            )
            .map_err(vk_err("vkAllocateMemory (D3D11)"))
        })();
        self.imported_image(vk_image, format, memory)
    }

    /// 取り込んだメモリーをイメージに結び付け、読むためのビューを作る。失敗したらどちらも破棄する。
    #[cfg(any(target_os = "linux", windows))]
    fn imported_image(
        &self,
        vk_image: vk::Image,
        format: vk::Format,
        memory: Result<vk::DeviceMemory, VrError>,
    ) -> Result<(Source, vk::DeviceMemory), VrError> {
        let d = &self.device;
        let bound =
            memory.and_then(
                |memory| match unsafe { d.bind_image_memory(vk_image, memory, 0) } {
                    Ok(()) => Ok(memory),
                    Err(e) => {
                        unsafe { d.free_memory(memory, None) };
                        Err(vk_err("vkBindImageMemory")(e))
                    }
                },
            );
        let memory = match bound {
            Ok(memory) => memory,
            Err(e) => {
                unsafe { d.destroy_image(vk_image, None) };
                return Err(e);
            }
        };
        let view = unsafe {
            d.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(vk_image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(format)
                    .subresource_range(color_range()),
                None,
            )
        };
        match view {
            Ok(view) => Ok((Source::Image(vk_image, view), memory)),
            Err(e) => {
                unsafe {
                    d.destroy_image(vk_image, None);
                    d.free_memory(memory, None);
                }
                Err(vk_err("vkCreateImageView")(e))
            }
        }
    }

    fn import_host(
        &self,
        ext: &ext::external_memory_host::Device,
        format: PixelFormat,
        ptr: *const u8,
        len: usize,
    ) -> Result<(Source, vk::DeviceMemory), VrError> {
        let d = &self.device;
        let mut external = vk::ExternalMemoryBufferCreateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::HOST_ALLOCATION_EXT);
        let buffer = unsafe {
            d.create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(len as u64)
                    .usage(vk::BufferUsageFlags::UNIFORM_TEXEL_BUFFER)
                    .push_next(&mut external),
                None,
            )
        }
        .map_err(vk_err("vkCreateBuffer"))?;
        let memory = (|| unsafe {
            let mut host_props = vk::MemoryHostPointerPropertiesEXT::default();
            (ext.fp().get_memory_host_pointer_properties_ext)(
                d.handle(),
                vk::ExternalMemoryHandleTypeFlags::HOST_ALLOCATION_EXT,
                ptr as *const c_void,
                &mut host_props,
            )
            .result()
            .map_err(vk_err("vkGetMemoryHostPointerPropertiesEXT"))?;
            let req = d.get_buffer_memory_requirements(buffer);
            let bits = req.memory_type_bits & host_props.memory_type_bits;
            let index = self.memory_type(bits, vk::MemoryPropertyFlags::empty())?;
            let mut import = vk::ImportMemoryHostPointerInfoEXT::default()
                .handle_type(vk::ExternalMemoryHandleTypeFlags::HOST_ALLOCATION_EXT)
                .host_pointer(ptr as *mut c_void);
            let memory = d
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(len as u64)
                        .memory_type_index(index)
                        .push_next(&mut import),
                    None,
                )
                .map_err(vk_err("vkAllocateMemory (host)"))?;
            if let Err(e) = d.bind_buffer_memory(buffer, memory, 0) {
                d.free_memory(memory, None);
                return Err(vk_err("vkBindBufferMemory")(e));
            }
            Ok(memory)
        })();
        let memory = match memory {
            Ok(memory) => memory,
            Err(e) => {
                unsafe { d.destroy_buffer(buffer, None) };
                return Err(e);
            }
        };
        // B と R はシェーダーで入れ替える（B8G8R8A8 のテクセルバッファーは対応が必須でない）。
        let _ = format;
        let view = unsafe {
            d.create_buffer_view(
                &vk::BufferViewCreateInfo::default()
                    .buffer(buffer)
                    .format(vk::Format::R8G8B8A8_UNORM)
                    .range(vk::WHOLE_SIZE),
                None,
            )
        };
        match view {
            Ok(view) => Ok((Source::Buffer(buffer, view), memory)),
            Err(e) => {
                unsafe {
                    d.destroy_buffer(buffer, None);
                    d.free_memory(memory, None);
                }
                Err(vk_err("vkCreateBufferView")(e))
            }
        }
    }

    /// 書き写すコマンドを `cmd` に記録する。書き先のビューとフレームバッファーを返す。
    #[allow(clippy::too_many_arguments)]
    fn record(
        &self,
        importer: &Importer,
        slot: usize,
        cmd: vk::CommandBuffer,
        target: vk::Image,
        image: &ExternalImage,
        source: &Source,
        layout: vk::ImageLayout,
    ) -> Result<(vk::ImageView, vk::Framebuffer), VrError> {
        let d = &self.device;
        let (width, height) = (image.width(), image.height());
        let view = unsafe {
            d.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(target)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(vk::Format::R8G8B8A8_UNORM)
                    .subresource_range(color_range()),
                None,
            )
        }
        .map_err(vk_err("vkCreateImageView"))?;
        let attachments = [view];
        let framebuffer = unsafe {
            d.create_framebuffer(
                &vk::FramebufferCreateInfo::default()
                    .render_pass(importer.render_pass)
                    .attachments(&attachments)
                    .width(width)
                    .height(height)
                    .layers(1),
                None,
            )
        };
        let framebuffer = match framebuffer {
            Ok(f) => f,
            Err(e) => {
                unsafe { d.destroy_image_view(view, None) };
                return Err(vk_err("vkCreateFramebuffer")(e));
            }
        };
        // 別の Vulkan デバイスが描画した画像は、書く側と同じく `GENERAL` のまま読む。
        #[cfg(target_os = "linux")]
        let opaque = matches!(image.memory(), Memory::OpaqueFd { .. });
        #[cfg(not(target_os = "linux"))]
        let opaque = false;
        let reading = if opaque {
            vk::ImageLayout::GENERAL
        } else {
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
        };
        let recorded = (|| unsafe {
            let (kind, params) = match (source, image.memory()) {
                (Source::Image(_, src), _) => {
                    let info = [vk::DescriptorImageInfo::default()
                        .sampler(importer.sampler)
                        .image_view(*src)
                        .image_layout(reading)];
                    let write = [vk::WriteDescriptorSet::default()
                        .dst_set(importer.sets[slot][KIND_IMAGE])
                        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                        .image_info(&info)];
                    d.update_descriptor_sets(&write, &[]);
                    let params = Params {
                        opaque: image.format().opaque().into(),
                        bgr: 0,
                        stride: 0,
                        offset: 0,
                    };
                    (KIND_IMAGE, params)
                }
                (Source::Buffer(_, src), Memory::Host(host)) => {
                    let views = [*src];
                    let write = [vk::WriteDescriptorSet::default()
                        .dst_set(importer.sets[slot][KIND_BUFFER])
                        .descriptor_type(vk::DescriptorType::UNIFORM_TEXEL_BUFFER)
                        .texel_buffer_view(&views)];
                    d.update_descriptor_sets(&write, &[]);
                    let params = Params {
                        opaque: image.format().opaque().into(),
                        bgr: image.format().bgr().into(),
                        stride: host.stride() / 4,
                        offset: (host.offset() / 4) as u32,
                    };
                    (KIND_BUFFER, params)
                }
                #[cfg(any(target_os = "linux", windows))]
                (Source::Buffer(..), _) => unreachable!("buffers come from host memory"),
            };
            d.begin_command_buffer(
                cmd,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
            .map_err(vk_err("vkBeginCommandBuffer"))?;
            // DMA-BUF は表示サーバー（外部のキュー）から、別のデバイスが描画した画像はそのデバイスから受け取る。
            let other = if cfg!(windows) || opaque {
                vk::QUEUE_FAMILY_EXTERNAL
            } else {
                vk::QUEUE_FAMILY_FOREIGN_EXT
            };
            let foreign = |src_image: vk::Image, acquire: bool| {
                let (from, to) = if acquire {
                    (other, self.queue_family)
                } else {
                    (self.queue_family, other)
                };
                let (old, new) = if acquire {
                    (vk::ImageLayout::GENERAL, reading)
                } else {
                    (reading, vk::ImageLayout::GENERAL)
                };
                vk::ImageMemoryBarrier::default()
                    .old_layout(old)
                    .new_layout(new)
                    .src_access_mask(if acquire {
                        vk::AccessFlags::empty()
                    } else {
                        vk::AccessFlags::SHADER_READ
                    })
                    .dst_access_mask(if acquire {
                        vk::AccessFlags::SHADER_READ
                    } else {
                        vk::AccessFlags::empty()
                    })
                    .src_queue_family_index(from)
                    .dst_queue_family_index(to)
                    .image(src_image)
                    .subresource_range(color_range())
            };
            if let Source::Image(src_image, _) = source {
                // 書いた側のシグナルはフラグメントシェーダーの前で待つ（[`Gpu::submit`]）ので、その後に続ける。
                let after = if opaque {
                    vk::PipelineStageFlags::FRAGMENT_SHADER
                } else {
                    vk::PipelineStageFlags::TOP_OF_PIPE
                };
                d.cmd_pipeline_barrier(
                    cmd,
                    after,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[foreign(*src_image, true)],
                );
            }
            d.cmd_begin_render_pass(
                cmd,
                &vk::RenderPassBeginInfo::default()
                    .render_pass(importer.render_pass)
                    .framebuffer(framebuffer)
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D::default(),
                        extent: vk::Extent2D { width, height },
                    }),
                vk::SubpassContents::INLINE,
            );
            d.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                importer.pipelines[kind],
            );
            d.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                importer.layouts[kind],
                0,
                &[importer.sets[slot][kind]],
                &[],
            );
            let bytes = std::slice::from_raw_parts(
                &params as *const Params as *const u8,
                size_of::<Params>(),
            );
            d.cmd_push_constants(
                cmd,
                importer.layouts[kind],
                vk::ShaderStageFlags::FRAGMENT,
                0,
                bytes,
            );
            d.cmd_set_viewport(
                cmd,
                0,
                &[vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: width as f32,
                    height: height as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                }],
            );
            d.cmd_set_scissor(
                cmd,
                0,
                &[vk::Rect2D {
                    offset: vk::Offset2D::default(),
                    extent: vk::Extent2D { width, height },
                }],
            );
            d.cmd_draw(cmd, 3, 1, 0, 0);
            d.cmd_end_render_pass(cmd);
            let mut barriers = vec![
                vk::ImageMemoryBarrier::default()
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(layout)
                    .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                    .dst_access_mask(vk::AccessFlags::MEMORY_READ)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(target)
                    .subresource_range(color_range()),
            ];
            if let Source::Image(src_image, _) = source {
                barriers.push(foreign(*src_image, false));
            }
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                    | vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &barriers,
            );
            d.end_command_buffer(cmd)
                .map_err(vk_err("vkEndCommandBuffer"))
        })();
        match recorded {
            Ok(()) => Ok((view, framebuffer)),
            Err(e) => {
                unsafe {
                    d.destroy_framebuffer(framebuffer, None);
                    d.destroy_image_view(view, None);
                }
                Err(e)
            }
        }
    }

    fn destroy_source(&self, source: Source, memory: vk::DeviceMemory) {
        let d = &self.device;
        unsafe {
            match source {
                Source::Image(image, view) => {
                    d.destroy_image_view(view, None);
                    d.destroy_image(image, None);
                }
                Source::Buffer(buffer, view) => {
                    d.destroy_buffer_view(view, None);
                    d.destroy_buffer(buffer, None);
                }
            }
            d.free_memory(memory, None);
        }
    }

    pub(super) fn destroy_transient(&self, t: Transient) {
        unsafe {
            self.device.destroy_framebuffer(t.framebuffer, None);
            self.device.destroy_image_view(t.target, None);
            if let Some(wait) = t.wait {
                self.device.destroy_semaphore(wait, None);
            }
        }
        if let Some((source, memory)) = t.source {
            self.destroy_source(source, memory);
        }
    }
}

/// 共有テクスチャーの画像を引く値（共有メモリーは再利用しない。マッピング解除後に取り込みを残せないため）。
#[cfg(windows)]
fn key(image: &ExternalImage) -> Option<Key> {
    let Memory::D3d11(texture) = image.memory() else {
        return None;
    };
    Some(Key {
        dev: 0,
        ino: std::os::windows::io::AsRawHandle::as_raw_handle(&**texture) as u64,
        modifier: 0,
        offset: 0,
        stride: 0,
        width: image.width(),
        height: image.height(),
        format: image.format(),
    })
}

/// 再利用できる取り込みが無い。
#[cfg(not(any(target_os = "linux", windows)))]
fn key(_: &ExternalImage) -> Option<Key> {
    None
}

/// GPU にある画像を引く値（共有メモリーは再利用しない。マッピング解除後に取り込みを残せないため）。
#[cfg(target_os = "linux")]
fn key(image: &ExternalImage) -> Option<Key> {
    if let Memory::OpaqueFd { fd, .. } = image.memory() {
        return Some(Key {
            // DMA-BUF の番号と重ならない。
            dev: u64::MAX,
            ino: fd.as_raw_fd() as u64,
            modifier: 0,
            offset: 0,
            stride: 0,
            width: image.width(),
            height: image.height(),
            format: image.format(),
        });
    }
    let Memory::DmaBuf {
        fd,
        modifier,
        offset,
        stride,
    } = image.memory()
    else {
        return None;
    };
    // fd は借りるだけで閉じない。
    let file = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd.as_raw_fd()) });
    let meta = file.metadata().ok()?;
    Some(Key {
        dev: meta.dev(),
        ino: meta.ino(),
        modifier: *modifier,
        offset: *offset,
        stride: *stride,
        width: image.width(),
        height: image.height(),
        format: image.format(),
    })
}

fn color_range() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(1)
        .layer_count(1)
}

#[cfg(test)]
mod tests {
    //! ランタイムを使わず、この GPU だけで取り込みと書き写しを検証する（`cargo test -p vr -- --ignored import`）。
    use super::*;
    use crate::HostMemory;
    use crate::gpu::{self, Image};
    use std::sync::atomic::{AtomicBool, Ordering};

    /// CI の lavapipe では共有メモリーの取り込みが揃うはずであり、検証せずに通ることを失敗にする。
    fn strict() -> bool {
        std::env::var_os("PANTHER_REQUIRE_GPU_IMPORT").is_some()
    }

    fn gpu() -> Gpu {
        let entry = gpu::entry().expect("Vulkan loader");
        let instance = gpu::create_instance(&entry, &[], |info| {
            unsafe { entry.create_instance(info, None) }
                .map(|i| i.handle())
                .map_err(vk_err("vkCreateInstance"))
        })
        .unwrap();
        let physical = unsafe { instance.enumerate_physical_devices() }.unwrap()[0];
        gpu::create_device(entry, instance, physical, &[], |instance, info| {
            unsafe { instance.create_device(physical, info, None) }
                .map(|d| d.handle())
                .map_err(vk_err("vkCreateDevice"))
        })
        .unwrap()
    }

    /// 4×2のピクセル（B, G, R, 未使用）と、書き写した結果の RGBA。
    fn pattern(stride: usize) -> (Vec<u8>, Vec<u8>) {
        let mut bgrx = vec![0u8; stride * 2];
        let mut rgba = Vec::new();
        for y in 0..2 {
            for x in 0..4 {
                let (r, g, b) = (x as u8 * 60, y as u8 * 200, 7 + x as u8);
                bgrx[y * stride + x * 4..][..4].copy_from_slice(&[b, g, r, 0]);
                rgba.extend([r, g, b, 255]);
            }
        }
        (bgrx, rgba)
    }

    fn target(gpu: &Gpu) -> Image {
        gpu.create_image(
            4,
            2,
            vk::ImageUsageFlags::TRANSFER_SRC
                | vk::ImageUsageFlags::TRANSFER_DST
                | vk::ImageUsageFlags::SAMPLED,
        )
        .unwrap()
    }

    #[test]
    #[ignore = "needs a Vulkan GPU"]
    fn shared_memory_is_drawn_as_rgba_and_returned_after_the_gpu_reads_it() {
        let mut gpu = gpu();
        let Some(align) = gpu.import_formats().and_then(|f| f.host_alignment) else {
            assert!(!strict(), "this GPU cannot import host memory");
            eprintln!("this GPU cannot import host memory");
            return;
        };
        let layout = std::alloc::Layout::from_size_align(align, align).unwrap();
        let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
        // 先頭から1行ぶん空けて置き、行の途中で終わる幅（行あたり5ピクセル）にする。
        let (bgrx, rgba) = pattern(20);
        unsafe { std::ptr::copy_nonoverlapping(bgrx.as_ptr(), ptr.add(20), bgrx.len()) };
        let released = Arc::new(AtomicBool::new(false));
        let flag = released.clone();
        // SAFETY: 確保した領域は、画像を返却した後に解放する。
        let memory = unsafe { HostMemory::new(ptr, align, 20, 20) };
        let image = ExternalImage::new(4, 2, PixelFormat::Bgrx, Memory::Host(memory), move || {
            flag.store(true, Ordering::Release)
        });
        let image = Arc::new(image.unwrap());
        let target = target(&gpu);
        gpu.convert(target.image, &image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .unwrap();
        drop(image);
        let read = gpu
            .download(target.image, 4, 2, vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .unwrap();
        assert_eq!(read, rgba);
        gpu.destroy_image(target);
        drop(gpu);
        assert!(
            released.load(Ordering::Acquire),
            "returned once the GPU is done"
        );
        unsafe { std::alloc::dealloc(ptr, layout) };
    }

    /// D3D11 が書いた共有テクスチャーを、書き終わりを CPU で待たずに読む。同じテクスチャーの取り込みは1回で済む。
    #[test]
    #[cfg(windows)]
    #[ignore = "needs a Vulkan GPU"]
    fn a_shared_d3d11_texture_is_imported_once_and_read_after_each_write() {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows::Win32::Foundation::{GENERIC_ALL, HMODULE};
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
        use windows::Win32::Graphics::Direct3D11::*;
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
        };
        use windows::Win32::Graphics::Dxgi::*;
        use windows::core::{Interface, PCWSTR};

        let mut gpu = gpu();
        let Some(luid) = gpu.import_formats().and_then(|f| f.gpu) else {
            assert!(!strict(), "this GPU cannot import D3D11 textures");
            eprintln!("this GPU cannot import D3D11 textures");
            return;
        };
        let (device, context) = unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().unwrap();
            let adapter = (0..)
                .map_while(|i| factory.EnumAdapters1(i).ok())
                .find(|a| {
                    let id = a.GetDesc1().unwrap().AdapterLuid;
                    [id.LowPart.to_le_bytes(), id.HighPart.to_le_bytes()].concat() == luid
                })
                .expect("the adapter Vulkan uses");
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .unwrap();
            (device.unwrap(), context.unwrap())
        };
        let texture = unsafe {
            let mut texture = None;
            device
                .CreateTexture2D(
                    &D3D11_TEXTURE2D_DESC {
                        Width: 4,
                        Height: 2,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC {
                            Count: 1,
                            Quality: 0,
                        },
                        Usage: D3D11_USAGE_DEFAULT,
                        BindFlags: (D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET).0 as u32,
                        CPUAccessFlags: 0,
                        MiscFlags: (D3D11_RESOURCE_MISC_SHARED_NTHANDLE
                            | D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX)
                            .0 as u32,
                    },
                    None,
                    Some(&mut texture),
                )
                .unwrap();
            texture.unwrap()
        };
        let handle = unsafe {
            texture
                .cast::<IDXGIResource1>()
                .unwrap()
                .CreateSharedHandle(None, GENERIC_ALL.0, PCWSTR::null())
                .unwrap()
        };
        let shared = Arc::new(unsafe { OwnedHandle::from_raw_handle(handle.0) });
        let mutex: IDXGIKeyedMutex = texture.cast().unwrap();
        let target = target(&gpu);
        for round in 0..3u8 {
            let bgra: Vec<u8> = (0..32).map(|i| i * 7 + round).collect();
            let mut rgba = bgra.clone();
            rgba.as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|p| p.swap(0, 2));
            unsafe {
                mutex.AcquireSync(0, 0).unwrap();
                context.UpdateSubresource(&texture, 0, None, bgra.as_ptr().cast(), 16, 0);
                mutex.ReleaseSync(0).unwrap();
                context.Flush();
            }
            let image = ExternalImage::new(
                4,
                2,
                PixelFormat::Bgra,
                Memory::D3d11(shared.clone()),
                || {},
            );
            let image = Arc::new(image.unwrap());
            gpu.convert(target.image, &image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .unwrap();
            let read = gpu
                .download(target.image, 4, 2, vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .unwrap();
            assert_eq!(read, rgba, "round {round}");
        }
        assert_eq!(gpu.cache.len(), 1, "imported once");
        // 書き込み元が持っている間は、しばらく使われなくても残す。
        gpu.cache[0].used -= UNUSED * 2;
        gpu.collect();
        assert_eq!(gpu.cache.len(), 1, "kept while the writer has it");
        // 書き込み元が破棄したテクスチャーは、再利用キャッシュにも残さない。
        drop(shared);
        gpu.wait_idle();
        gpu.collect();
        assert!(gpu.cache.is_empty(), "forgotten once the writer is gone");
        gpu.collect();
        assert!(gpu.retired.is_empty(), "and freed without another import");
        gpu.destroy_image(target);
    }

    #[test]
    #[cfg(target_os = "linux")]
    #[ignore = "needs a Vulkan GPU"]
    fn dmabuf_is_imported_and_drawn_as_rgba() {
        let mut gpu = gpu();
        // lavapipe は VK_EXT_image_drm_format_modifier を公開しないため、CI ではここで終了する（実 GPU が要る）。
        let Some(formats) = gpu.import_formats() else {
            eprintln!("this GPU cannot import DMA-BUF");
            return;
        };
        let modifiers = formats.modifiers(PixelFormat::Bgrx).to_vec();
        if modifiers.is_empty() {
            eprintln!("this GPU cannot import DMA-BUF");
            return;
        }
        // 表示サーバーの代わりに、この GPU で DMA-BUF を書き出す。
        let d = gpu.device.clone();
        let fd_ext = khr::external_memory_fd::Device::new(&gpu.instance, &d);
        let mut list =
            vk::ImageDrmFormatModifierListCreateInfoEXT::default().drm_format_modifiers(&modifiers);
        let mut external = vk::ExternalMemoryImageCreateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let source = unsafe {
            d.create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(vk::Format::B8G8R8A8_UNORM)
                    .extent(vk::Extent3D {
                        width: 4,
                        height: 2,
                        depth: 1,
                    })
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
                    .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
                    .push_next(&mut external)
                    .push_next(&mut list),
                None,
            )
        }
        .unwrap();
        let req = unsafe { d.get_image_memory_requirements(source) };
        let mut export = vk::ExportMemoryAllocateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(source);
        let memory = unsafe {
            d.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(req.size)
                    .memory_type_index(
                        gpu.memory_type(
                            req.memory_type_bits,
                            vk::MemoryPropertyFlags::DEVICE_LOCAL,
                        )
                        .unwrap(),
                    )
                    .push_next(&mut export)
                    .push_next(&mut dedicated),
                None,
            )
        }
        .unwrap();
        unsafe { d.bind_image_memory(source, memory, 0) }.unwrap();
        let modifier_ext = ext::image_drm_format_modifier::Device::new(&gpu.instance, &d);
        let mut props = vk::ImageDrmFormatModifierPropertiesEXT::default();
        unsafe { modifier_ext.get_image_drm_format_modifier_properties(source, &mut props) }
            .unwrap();
        let plane = unsafe {
            d.get_image_subresource_layout(
                source,
                vk::ImageSubresource::default()
                    .aspect_mask(vk::ImageAspectFlags::MEMORY_PLANE_0_EXT),
            )
        };
        let (bgrx, rgba) = pattern(16);
        gpu.upload(source, 4, 2, &bgrx, vk::ImageLayout::GENERAL)
            .unwrap();
        gpu.wait_idle();
        let fd = unsafe {
            fd_ext.get_memory_fd(
                &vk::MemoryGetFdInfoKHR::default()
                    .memory(memory)
                    .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT),
            )
        }
        .unwrap();
        let image = ExternalImage::new(
            4,
            2,
            PixelFormat::Bgrx,
            Memory::DmaBuf {
                fd: unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) },
                modifier: props.drm_format_modifier,
                offset: plane.offset as u32,
                stride: plane.row_pitch as u32,
            },
            || {},
        );
        let image = Arc::new(image.unwrap());
        let target = target(&gpu);
        gpu.convert(target.image, &image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .unwrap();
        let read = gpu
            .download(target.image, 4, 2, vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .unwrap();
        assert_eq!(read, rgba, "modifier {:#x}", props.drm_format_modifier);
        // 表示サーバーが同じバッファーに次の画面を書いても、取り込みを再利用して新しい内容を読む。
        let (mut bgrx, _) = pattern(16);
        bgrx.iter_mut().for_each(|v| *v = 255 - *v);
        gpu.upload(source, 4, 2, &bgrx, vk::ImageLayout::GENERAL)
            .unwrap();
        gpu.convert(target.image, &image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .unwrap();
        let read = gpu
            .download(target.image, 4, 2, vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .unwrap();
        assert_eq!(&read[..4], [255, 255, 255 - 7, 255]);
        assert_eq!(gpu.cache.len(), 1, "imported once");
        gpu.wait_idle();
        gpu.destroy_image(target);
        unsafe {
            d.destroy_image(source, None);
            d.free_memory(memory, None);
        }
    }
}
