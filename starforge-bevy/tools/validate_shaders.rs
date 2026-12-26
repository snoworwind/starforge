//! Run with tools/validate_shaders.py. Resolve the actual Bevy modules and
//! specialize the fragment stage without a window, a GPU, or a new Cargo target.
use std::{borrow::Cow, path::PathBuf, process::ExitCode};
use wesl::{
    Resolver,
    error::ResolveError,
    syntax::{ModulePath, PathOrigin},
};

const MATERIAL_GROUP: u32 = 3;
const TERRAIN: &str = "block_surface";
const WATER: &str = "water_reflection";
const PLANET: &str = "orbital_planet";
const MESH: &str = "MESH_PIPELINE VERTEX_OUTPUT_INSTANCE_INDEX VERTEX_POSITIONS VERTEX_NORMALS
    VIEW_PROJECTION_PERSPECTIVE SHADOW_FILTER_METHOD_GAUSSIAN DISTANCE_FOG
    AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3 AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_6
    PCSS_SAMPLERS_AVAILABLE";
const ATLAS: &str = "VERTEX_COLORS VERTEX_UVS VERTEX_UVS_A VERTEX_TANGENTS";
const OCEAN: &str = "VERTEX_COLORS";
const DEPTH: &str = "DEPTH_PREPASS";
const MSAA: &str = "DEPTH_PREPASS MULTISAMPLED";
const NORMALS: &str = "DEPTH_PREPASS NORMAL_PREPASS SCREEN_SPACE_AMBIENT_OCCLUSION
    STANDARD_MATERIAL_NORMAL_MAP";
const VARIANTS: &[(&str, &str, &[&str])] = &[
    (PLANET, "orbit", &[]),
    (WATER, "normal_ssr", &[ATLAS, NORMALS, "CONTACT_SHADOWS"]),
    (WATER, "ssr", &[ATLAS, DEPTH]),
    (WATER, "ocean_ssr", &[OCEAN, DEPTH]),
    (WATER, "no_depth", &[ATLAS]),
    (WATER, "ocean_no_depth", &[OCEAN]),
    (WATER, "msaa", &[ATLAS, MSAA]),
    (WATER, "ocean_msaa", &[OCEAN, MSAA]),
    (
        TERRAIN,
        "normal_relief",
        &[ATLAS, NORMALS, "CONTACT_SHADOWS"],
    ),
    (TERRAIN, "normal_masked", &[ATLAS, NORMALS, "MAY_DISCARD"]),
    (TERRAIN, "relief", &[ATLAS, DEPTH]),
    (TERRAIN, "masked", &[ATLAS, "MAY_DISCARD"]),
    (
        TERRAIN,
        "no_tangent",
        &["VERTEX_COLORS VERTEX_UVS VERTEX_UVS_A", DEPTH],
    ),
    (
        TERRAIN,
        "no_color",
        &["VERTEX_UVS VERTEX_UVS_A VERTEX_TANGENTS"],
    ),
    (TERRAIN, "bare", &[]),
];

// Match the virtual constants package and nested package resolution in
// bevy_shader::shader_cache. Source roots come from the locked Cargo build.
struct ShaderResolver {
    constants: String,
}

impl Resolver for ShaderResolver {
    fn resolve_source(&self, module: &ModulePath) -> Result<Cow<'_, str>, ResolveError> {
        let path = self.canonical_path(module);
        let root = match &path.origin {
            PathOrigin::Absolute => Some(PathBuf::from("assets")),
            PathOrigin::Package(name) if name == "constants" && path.components.is_empty() => {
                return Ok(Cow::Borrowed(&self.constants));
            }
            PathOrigin::Package(name) => {
                std::env::var_os(format!("SHADER_SRC_{name}")).map(PathBuf::from)
            }
            _ => None,
        };
        let mut file = root.ok_or_else(|| {
            ResolveError::ModuleNotFound(path.clone(), "unknown shader package".into())
        })?;
        file.extend(&path.components);
        file.set_extension("wesl");
        std::fs::read_to_string(&file)
            .map(Cow::Owned)
            .map_err(|e| ResolveError::ModuleNotFound(path, format!("{} {e}", file.display())))
    }

    fn canonical_path(&self, path: &ModulePath) -> ModulePath {
        let mut canonical = path.clone();
        if let PathOrigin::Package(pkg) = &mut canonical.origin
            && let Some((_, name)) = pkg.rsplit_once('/')
        {
            *pkg = name.to_owned();
        }
        canonical
    }
}

fn check(name: &str, features: &[&str]) -> Result<(), String> {
    let id = ModulePath {
        origin: PathOrigin::Absolute,
        components: vec!["shaders".into(), format!("{name}.wesl")],
    };
    let mut options = wesl::CompileOptions {
        imports: true,
        condcomp: true,
        visibility: false,
        ..Default::default()
    };
    for flag in MESH
        .split_whitespace()
        .chain(features.iter().flat_map(|s| s.split_whitespace()))
    {
        options.features.flags.insert(flag.to_string(), true.into());
    }
    // Desktop forward renderer limits in bevy_pbr.
    let mut constants = String::new();
    for (key, value) in [
        ("MATERIAL_BIND_GROUP", MATERIAL_GROUP),
        ("MAX_DIRECTIONAL_LIGHTS", 10),
        ("MAX_CASCADES_PER_LIGHT", 4),
        ("MAX_RECT_LIGHTS", 8),
        ("SCREEN_SPACE_SPECULAR_TRANSMISSION_BLUR_TAPS", 8),
    ] {
        options.features.flags.insert(key.to_string(), true.into());
        constants.push_str(&format!("const {key} = {value};\n"));
    }
    let resolver = ShaderResolver { constants };
    let compiled =
        wesl::compile(&id, &options, &resolver).map_err(|e| e.diagnostic().render_plain())?;
    let src = compiled.to_string();
    let module = naga::front::wgsl::parse_str(&src).map_err(|e| e.emit_to_string(&src))?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .map_err(|e| e.emit_to_string(&src))?;

    if !module
        .entry_points
        .iter()
        .any(|e| e.stage == naga::ShaderStage::Fragment && e.name == "fragment")
    {
        return Err("missing fragment entry point".into());
    }
    // Verify the specialization actually covers the intended branches.
    let has = |flag: &str| options.features.flags.contains_key(flag);
    let ssr = name == WATER && has(DEPTH) && !has("MULTISAMPLED");
    let relief = name == TERRAIN && has("VERTEX_UVS_A") && has("VERTEX_TANGENTS");
    for (function, expected) in [
        ("reflect_scene", ssr),
        ("through_water", ssr && has("VERTEX_UVS_A")),
        ("relief_hit", relief),
    ] {
        let present = module
            .functions
            .iter()
            .any(|(_, f)| f.name.as_deref().is_some_and(|s| s.ends_with(function)));
        if present != expected {
            return Err(format!(
                "expected {function} presence {expected}, found {present}"
            ));
        }
    }
    // Cross-check the material extensions in materials.rs, materials/shared.rs
    // and space/planet.rs. WESL strips unused bindings along with dead code.
    let (bindings, slot, fields): (&[u32], u32, &[&str]) = match name {
        PLANET => (
            &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13],
            7,
            &["layers", "air", "cloud"],
        ),
        WATER => (
            if ssr {
                &[101, 102, 103, 104]
            } else {
                &[101, 102, 103]
            },
            101,
            &[
                "sun_dir_time",
                "sky_zenith",
                "sky_horizon",
                "sun_color_cloud",
                "cloud_layer",
                "surface",
                "reflection_range",
            ],
        ),
        TERRAIN => (
            if relief { &[101, 102] } else { &[102] },
            102,
            &["sun_wet", "tint_strength", "terrain_sky", "wave", "echo"],
        ),
        _ => unreachable!(),
    };
    let mut active = Vec::new();
    let mut uniform = None;
    for (_, var) in module.global_variables.iter() {
        if let Some(b) = var.binding
            && b.group == MATERIAL_GROUP
            && (name == PLANET || b.binding >= 101)
        {
            active.push(b.binding);
            if b.binding == slot && var.space == naga::AddressSpace::Uniform {
                uniform = Some(&module.types[var.ty].inner);
            }
        }
    }
    active.sort_unstable();
    if active != bindings {
        return Err(format!(
            "expected material bindings {bindings:?}, found {active:?}"
        ));
    }
    let Some(naga::TypeInner::Struct { members, span }) = uniform else {
        return Err(format!("missing uniform struct at binding {slot}"));
    };
    if *span != 16 * fields.len() as u32 || members.len() != fields.len() {
        return Err(format!(
            "unexpected uniform size at binding {slot}, got {span} bytes"
        ));
    }
    for (i, (member, field)) in members.iter().zip(fields).enumerate() {
        if member.name.as_deref() != Some(*field)
            || member.offset != 16 * i as u32
            || !matches!(
                module.types[member.ty].inner,
                naga::TypeInner::Vector {
                    size: naga::VectorSize::Quad,
                    scalar: naga::Scalar::F32
                }
            )
        {
            return Err(format!(
                "expected {field} as vec4f at uniform offset {}",
                16 * i
            ));
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let mut failures = 0;
    for &(name, variant, flags) in VARIANTS {
        match check(name, flags) {
            Ok(()) => println!("PASS {name}/{variant}"),
            Err(e) => {
                failures += 1;
                eprintln!("FAIL {name}/{variant}\n{e}");
            }
        }
    }
    println!(
        "{} shader variants checked, {failures} failed",
        VARIANTS.len()
    );
    if failures == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
