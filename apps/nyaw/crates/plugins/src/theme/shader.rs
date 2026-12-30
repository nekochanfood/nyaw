//! GLSL の関数を1つだけ受け取り、各バックエンドの矩形描画に組み込む。
use naga::{
    ShaderStage, Statement,
    front::glsl,
    valid::{Capabilities, ValidationFlags, Validator},
};

fn parse(source: &str) -> Result<(naga::Module, naga::valid::ModuleInfo), String> {
    if source.len() > 8192 || source.contains(['#', '[', ']']) || source.matches(';').count() > 64 {
        return Err("shader exceeds limits or contains arrays or preprocessor directives".into());
    }
    // レンダラーの組み込み関数を使う GLSL として型検査し、実装はネイティブ側の関数と結合する。
    let stub = "vec3 accent_color() { return vec3(0.0); } vec4 backdrop(vec2 delta) { return vec4(delta, 0.0, 0.0); }";
    let text = format!("#version 450\n{stub}\n{source}\nvoid main() {{}}");
    let mut module = glsl::Frontend::default()
        .parse(&glsl::Options::from(ShaderStage::Fragment), &text)
        .map_err(|e| e.emit_to_string(&text))?;
    // GLSL の解析に必要な仮の main を捨て、矩形の描画関数だけを渡す。
    if module.functions.len() != 4 {
        return Err("expected only material_rgb".into());
    }
    module.entry_points.clear();
    let functions: Vec<_> = module.functions.drain().take(3).collect();
    for (_, f, span) in functions {
        module.functions.append(f, span);
    }
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .map_err(|e| e.emit_to_string(&text))?;
    let function = module
        .functions
        .iter()
        .last()
        .map(|(_, f)| f)
        .ok_or("missing material_rgb")?;
    if function.name.as_deref() != Some("material_rgb")
        || !module.global_variables.is_empty()
        || !module.constants.is_empty()
        || function.expressions.len() > 1024
        || !function.body.iter().all(|s| {
            matches!(
                s,
                Statement::Emit(_) | Statement::Store { .. } | Statement::Return { .. }
            ) || matches!(s, Statement::Call { function, .. } if function.index() < 2)
        })
    {
        return Err("provide one straight-line material_rgb function without globals".into());
    }
    use naga::{Scalar, TypeInner, VectorSize};
    let rgb = TypeInner::Vector {
        size: VectorSize::Tri,
        scalar: Scalar::F32,
    };
    let xy = TypeInner::Vector {
        size: VectorSize::Bi,
        scalar: Scalar::F32,
    };
    let scalar = TypeInner::Scalar(Scalar::F32);
    if function.result.as_ref().map(|r| &module.types[r.ty].inner) != Some(&rgb)
        || !function
            .arguments
            .iter()
            .map(|a| &module.types[a.ty].inner)
            .eq([&rgb, &xy, &xy, &scalar, &scalar, &scalar])
    {
        return Err("expected vec3 material_rgb(vec3, vec2, vec2, float, float, float)".into());
    }
    Ok((module, info))
}

fn link(mut code: String) -> Result<String, String> {
    // バックエンドが仮関数の前に出力した補助関数は残す。
    for intrinsic in [" accent_color(", " backdrop("] {
        let name = code.find(intrinsic).ok_or("missing backdrop intrinsic")?;
        let start = code[..name].rfind('\n').map_or(0, |i| i + 1);
        let end = code[name..].find('}').ok_or("invalid backdrop intrinsic")?;
        code.replace_range(start..=name + end, "");
    }
    Ok(code)
}

pub(super) fn install(source: &str, effects: &mut super::Effects) -> Result<(), String> {
    let (module, info) = parse(source)?;
    #[cfg(windows)]
    {
        use naga::back::hlsl;
        let mut code = String::new();
        hlsl::Writer::new(&mut code, &Default::default(), &Default::default())
            .write(&module, &info, None)
            .map_err(|e| e.to_string())?;
        effects.shader = Some(gpui_renderer_d3d11::Material::compile(&link(code)?)?);
    }
    #[cfg(target_os = "linux")]
    {
        let code =
            naga::back::wgsl::write_string(&module, &info, naga::back::wgsl::WriterFlags::empty())
                .map_err(|e| e.to_string())?;
        effects.shader = Some(gpui_renderer_wgpu::Material::new(link(code)?)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_control_flow_and_wrong_signatures() {
        assert!(parse("vec3 material_rgb() { return vec3(0.0); }").is_err());
        assert!(parse("vec3 material_rgb(vec3 b, vec2 uv, vec2 size, float d, float r, float s) { while (true) {} return b; }").is_err());
    }

    #[test]
    fn compiles_the_pack_for_vulkan() {
        let (module, info) = parse(include_str!(
            "../../../../plugins/extras/theme/shaders/aqua-glass.glsl"
        ))
        .unwrap();
        let code =
            naga::back::wgsl::write_string(&module, &info, naga::back::wgsl::WriterFlags::empty())
                .unwrap();
        let code = link(code).unwrap();
        assert!(code.contains("backdrop("));
        let source = concat!(
            include_str!(
                "../../../../../../packages/libpanther/vendor/gpui_renderer_wgpu/src/shaders.wgsl"
            ),
            include_str!(
                "../../../../../../packages/libpanther/vendor/gpui_renderer_wgpu/src/shaders_storage.wgsl"
            )
        );
        let source = source
            .replace("// MATERIAL_BEGIN", &format!("{code}\n/*"))
            .replace("// MATERIAL_END", "*/");
        let module = naga::front::wgsl::parse_str(&source)
            .map_err(|e| e.emit_to_string(&source))
            .unwrap();
        let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap();
        let pipeline = naga::back::spv::PipelineOptions {
            shader_stage: ShaderStage::Fragment,
            entry_point: "fs_quad".into(),
        };
        naga::back::spv::write_vec(&module, &info, &Default::default(), Some(&pipeline)).unwrap();
    }
}
