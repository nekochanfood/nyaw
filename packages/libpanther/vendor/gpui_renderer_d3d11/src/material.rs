use std::sync::{Arc, RwLock};
use windows::{Win32::Graphics::Direct3D::Fxc::D3DCompile, core::s};

// PANTHER: one selected theme across all windows, with a shader per device.
static CURRENT: RwLock<Option<Material>> = RwLock::new(None);

#[derive(Clone)]
pub struct Material {
    bytes: Arc<[u8]>,
    samples_backdrop: bool,
}

impl std::fmt::Debug for Material {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Material")
            .field("bytes", &self.bytes.len())
            .field("samples_backdrop", &self.samples_backdrop)
            .finish()
    }
}

impl PartialEq for Material {
    fn eq(&self, other: &Self) -> bool {
        self.samples_backdrop == other.samples_backdrop
            && (Arc::ptr_eq(&self.bytes, &other.bytes) || self.bytes == other.bytes)
    }
}

impl Material {
    pub fn select(program: Option<Self>) {
        *CURRENT.write().unwrap() = program;
    }

    pub(crate) fn current() -> Option<Self> {
        CURRENT.read().unwrap().clone()
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn samples_backdrop(&self) -> bool {
        self.samples_backdrop
    }

    fn inject(function: &str, source: &str) -> Result<String, String> {
        let (before, rest) = source
            .split_once("// MATERIAL_BEGIN")
            .ok_or("missing MATERIAL_BEGIN marker")?;
        let (_, after) = rest
            .split_once("// MATERIAL_END")
            .ok_or("missing MATERIAL_END marker")?;
        Ok(format!("{before}{function}\n// MATERIAL_END{after}"))
    }

    /// Compile a validated material function into the existing quad shader.
    pub fn compile(function: &str) -> Result<Self, String> {
        let source = Self::inject(function, include_str!("shaders.hlsl"))?;
        let (mut code, mut errors) = (None, None);
        // Both blobs own their buffers until the bytes have been copied.
        unsafe {
            let result = D3DCompile(
                source.as_ptr().cast(),
                source.len(),
                None,
                None,
                None,
                s!("quad_fragment"),
                s!("ps_5_0"),
                0,
                0,
                &mut code,
                Some(&mut errors),
            );
            if let Err(err) = result {
                return Err(errors.map_or_else(
                    || err.to_string(),
                    |blob| {
                        String::from_utf8_lossy(std::slice::from_raw_parts(
                            blob.GetBufferPointer().cast(),
                            blob.GetBufferSize(),
                        ))
                        .into_owned()
                    },
                ));
            }
            let blob = code.ok_or("no compiled shader")?;
            Ok(Self {
                bytes: Arc::from(std::slice::from_raw_parts(
                    blob.GetBufferPointer().cast(),
                    blob.GetBufferSize(),
                )),
                samples_backdrop: function.contains("backdrop("),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inject_replaces_only_the_marked_stub() {
        let source = "head\n// MATERIAL_BEGIN\nstub\n// MATERIAL_END\ntail";
        let out = Material::inject("fn body()", source).unwrap();
        assert_eq!(out, "head\nfn body()\n// MATERIAL_END\ntail");
        assert!(Material::inject("fn body()", "no markers").is_err());
    }
}
