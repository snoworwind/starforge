//! Run with tools/validate_shaders.py. Resolve the actual Bevy modules and
//! specialize the render stages without a window, a GPU, or a new Cargo target.
use std::{borrow::Cow, path::PathBuf, process::ExitCode};
use wesl::{
    Resolver,
    error::ResolveError,
    syntax::{ModulePath, PathOrigin},
};

const MATERIAL_GROUP: u32 = 3;
const TERRAIN: &str = "block_surface";
const WATER: &str = "water_reflection";
const SOL_GLOBE: &str = "voyage/planets/globe";
const SOL_SKY: &str = "voyage/sky/celestial";
const SOL_CLOUDS: &str = "voyage/sky/low_clouds";
const SOL_CABIN: &str = "voyage/ships/cabin";
const SOL_GROUND: &str = "voyage/surface/strata";
const SOL_LEAVES: &str = "voyage/surface/foliage";
const SOL_DEPTH: &str = "voyage/surface/foliage_prepass";
const SOL_ENTRY: &str = "voyage/entry";
const SEA_VERTEX: &str = "voyage/surface/ocean_vertex";
const SEA_DEPTH: &str = "voyage/surface/ocean_prepass";
const SOL_SEA: &str = "voyage/surface/ocean";
const SOL_LOD: &str = "VERTEX_UVS_B VISIBILITY_RANGE_DITHER CONTACT_SHADOWS";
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

// MeshShaderPlugin pulls raw words from the slab in all three passes.
// Directional shadows keep the same stride but omit normal/tangent inputs.
const GEOMETRY: &str = "geometry";
const PULLED: &str = "VERTEX_OUTPUT_INSTANCE_INDEX VERTEX_POSITIONS VERTEX_UVS VERTEX_UVS_A
    VERTEX_COLORS AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3 AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_6";
const FORWARD: &str =
    "MESH_PIPELINE VIEW_PROJECTION_PERSPECTIVE VERTEX_NORMALS VISIBILITY_RANGE_DITHER";
const PREPASS: &str = "PREPASS_PIPELINE VIEW_PROJECTION_PERSPECTIVE DEPTH_PREPASS PREPASS_FRAGMENT
    NORMAL_PREPASS NORMAL_PREPASS_OR_DEFERRED_PREPASS VERTEX_NORMALS VISIBILITY_RANGE_DITHER
    MOTION_VECTOR_PREPASS MOTION_VECTOR_PREPASS_OR_DEFERRED_PREPASS";
const SHADOW: &str = "PREPASS_PIPELINE VIEW_PROJECTION_ORTHOGRAPHIC DEPTH_PREPASS";
const GRASS: &str = "SOL_WIND UNORM16_UV UNORM8_COLOR";
const TREE: &str = "SOL_WIND UNORM16_UV MAY_DISCARD";
const ROCK: &str = "SNORM16_NORMAL VERTEX_TANGENTS SNORM16_TANGENT";
const VARIANTS: &[(&str, &str, &[&str])] = &[
    (GEOMETRY, "grass", &[FORWARD, GRASS, "SNORM8_NORMAL"]),
    (
        GEOMETRY,
        "grass_prepass",
        &[PREPASS, GRASS, "SNORM8_NORMAL"],
    ),
    (GEOMETRY, "grass_shadow", &[SHADOW, GRASS]),
    (GEOMETRY, "tree", &[FORWARD, TREE, "SNORM8_NORMAL"]),
    (GEOMETRY, "tree_prepass", &[PREPASS, TREE, "SNORM8_NORMAL"]),
    (GEOMETRY, "tree_shadow", &[SHADOW, TREE]),
    (GEOMETRY, "rock", &[FORWARD, ROCK]),
    (GEOMETRY, "rock_prepass", &[PREPASS, ROCK]),
    (GEOMETRY, "rock_shadow", &[SHADOW]),
    (SOL_GLOBE, "orbit", &["VERTEX_UVS VERTEX_UVS_A"]),
    (SOL_SKY, "sky", &[]),
    (
        SOL_LEAVES,
        "tree",
        &["VERTEX_COLORS VERTEX_UVS VERTEX_UVS_A VISIBILITY_RANGE_DITHER"],
    ),
    (
        SOL_LEAVES,
        "forest_sun",
        &[
            NORMALS,
            "VERTEX_COLORS VERTEX_UVS VERTEX_UVS_A ENVIRONMENT_MAP CONTACT_SHADOWS MAY_DISCARD",
        ],
    ),
    (
        SOL_LEAVES,
        "forest_msaa",
        &["VERTEX_COLORS VERTEX_UVS VERTEX_UVS_A MULTISAMPLED MAY_DISCARD"],
    ),
    (
        SOL_DEPTH,
        "motion",
        &[
            "VERTEX_COLORS VERTEX_UVS VERTEX_UVS_A VISIBILITY_RANGE_DITHER MOTION_VECTOR_PREPASS NORMAL_PREPASS_OR_DEFERRED_PREPASS",
        ],
    ),
    (
        SOL_DEPTH,
        "shadow",
        &["VERTEX_COLORS VERTEX_UVS VERTEX_UVS_A VISIBILITY_RANGE_DITHER"],
    ),
    (
        SOL_CABIN,
        "pressure_glass_ssao",
        &[
            NORMALS,
            "VERTEX_COLORS VERTEX_UVS VERTEX_UVS_A STANDARD_MATERIAL_CLEARCOAT LOAD_PREPASS_NORMALS ENVIRONMENT_MAP",
        ],
    ),
    (
        SOL_CABIN,
        "pressure_glass",
        &["VERTEX_COLORS VERTEX_UVS VERTEX_UVS_A STANDARD_MATERIAL_CLEARCOAT"],
    ),
    (
        SOL_CABIN,
        "day",
        &[ATLAS, NORMALS, "ENVIRONMENT_MAP CONTACT_SHADOWS"],
    ),
    (
        SOL_CABIN,
        "no_probe",
        &[ATLAS, "STANDARD_MATERIAL_NORMAL_MAP"],
    ),
    (SOL_ENTRY, "plasma", &["VERTEX_COLORS"]),
    (SOL_CLOUDS, "depth", &[DEPTH]),
    (SOL_CLOUDS, "msaa", &[MSAA]),
    (SOL_CLOUDS, "no_depth", &[]),
    (
        SOL_GROUND,
        "lod",
        &[
            ATLAS,
            NORMALS,
            SOL_LOD,
            "ENVIRONMENT_MAP MOTION_VECTOR_PREPASS",
        ],
    ),
    (
        SOL_GROUND,
        "surface",
        &[ATLAS, "VERTEX_UVS_B STANDARD_MATERIAL_NORMAL_MAP"],
    ),
    (SEA_VERTEX, "water", &[ATLAS, "VERTEX_UVS_B"]),
    (SEA_VERTEX, "transition", &[ATLAS, SOL_LOD]),
    (SEA_DEPTH, "depth", &[ATLAS, SOL_LOD]),
    (
        SEA_DEPTH,
        "velocity",
        &[
            ATLAS,
            SOL_LOD,
            "MOTION_VECTOR_PREPASS NORMAL_PREPASS_OR_DEFERRED_PREPASS",
        ],
    ),
    (SOL_SEA, "lod", &[ATLAS, NORMALS, SOL_LOD]),
    (SOL_SEA, "surface", &[ATLAS, "VERTEX_UVS_B"]),
    (SOL_SEA, "open", &[ATLAS]),
    (
        SOL_SEA,
        "sky_probe",
        &[ATLAS, NORMALS, SOL_LOD, "ENVIRONMENT_MAP"],
    ),
    (SOL_SEA, "surf_msaa", &[ATLAS, "VERTEX_UVS_B", MSAA]),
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

fn check_geometry(
    module: &naga::Module,
    src: &str,
    has: impl Fn(&str) -> bool,
) -> Result<(), String> {
    if !module.entry_points.iter().any(|e| {
        e.stage == naga::ShaderStage::Mesh
            && e.name == "emit_geometry"
            && e.workgroup_size == [32, 1, 1]
    }) {
        return Err("missing 32-lane emit_geometry mesh entry point".into());
    }
    // Reading normalized bytes as raw floats is also valid WGSL. Check
    // which unpack instructions actually survived specialization.
    use naga::{Expression, MathFunction::*};
    let (_, load) = module
        .functions
        .iter()
        .find(|(_, f)| f.name.as_deref() == Some("load_vertex"))
        .ok_or("missing mesh vertex loader")?;
    for (op, expected) in [
        (Unpack4x8snorm, usize::from(has("SNORM8_NORMAL"))),
        (Unpack4x8unorm, usize::from(has("UNORM8_COLOR"))),
        (Unpack2x16unorm, usize::from(has("UNORM16_UV"))),
        (
            Unpack2x16snorm,
            2 * (usize::from(has("SNORM16_NORMAL")) + usize::from(has("SNORM16_TANGENT"))),
        ),
    ] {
        let actual = load
            .expressions
            .iter()
            .filter(|(_, e)| matches!(e, Expression::Math { fun, .. } if *fun == op))
            .count();
        if actual != expected {
            return Err(format!(
                "expected {expected} {op:?} operations, found {actual}"
            ));
        }
    }
    if src.contains(".visibility_range_dither") != has("VISIBILITY_RANGE_DITHER") {
        return Err("incorrect mesh dither output".into());
    }

    // Wind moves the current position and, in the velocity pass, the previous one.
    let wind = has("SOL_WIND");
    let samples = module.functions.iter()
        .flat_map(|(_, f)| f.expressions.iter())
        .filter(|(_, e)| matches!(e, Expression::CallResult(callee)
            if module.functions[*callee].name.as_deref().is_some_and(|n| n.ends_with("wind_offset"))))
        .count();
    let expected = usize::from(wind) * (1 + usize::from(has("MOTION_VECTOR_PREPASS")));
    if samples != expected {
        return Err(format!("expected {expected} wind samples, found {samples}"));
    }
    // Bevy's view group lacks mesh-stage visibility. Geometry gets its own
    // camera at (2, 10), and only the Wind uniforms may use the material group.
    let mut bindings: Vec<_> = module
        .global_variables
        .iter()
        .filter_map(|(_, v)| v.binding.map(|b| (b.group, b.binding)))
        .collect();
    bindings.sort_unstable();
    let mut layout = vec![(2, 0), (2, 9), (2, 10), (2, 11), (2, 12), (2, 13), (2, 14)];
    if wind {
        layout.extend([(MATERIAL_GROUP, 101), (MATERIAL_GROUP, 103)]);
    }
    if bindings != layout {
        return Err(format!(
            "expected mesh bindings {layout:?}, found {bindings:?}"
        ));
    }
    Ok(())
}

fn check(name: &str, features: &[&str]) -> Result<(), String> {
    let directory = if name.contains('/') { "" } else { "shaders/" };
    let id = ModulePath {
        origin: PathOrigin::Absolute,
        components: format!("{directory}{name}.wesl")
            .split('/')
            .map(String::from)
            .collect(),
    };
    let mut options = wesl::CompileOptions {
        imports: true,
        condcomp: true,
        visibility: false,
        ..Default::default()
    };
    let base = if name == GEOMETRY { PULLED } else { MESH };
    for flag in base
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
    let has = |flag: &str| options.features.flags.contains_key(flag);
    if name == GEOMETRY {
        // Word offsets in the 24-byte grass, 36-byte tree and 52-byte rock layouts.
        let (stride, uv, color) = if has("UNORM8_COLOR") {
            (6, 4, 5)
        } else if has("SOL_WIND") {
            (9, 4, 5)
        } else {
            (13, 5, 9)
        };
        constants.push_str(&format!(
            "const STRIDE = {stride}; const OFFSET_POS = 0; const OFFSET_UV = {uv}; const OFFSET_COLOR = {color};\n"
        ));
        if has("VERTEX_NORMALS") {
            constants.push_str("const OFFSET_NORMAL = 3;\n");
        }
        if has("VERTEX_TANGENTS") {
            constants.push_str("const OFFSET_TANGENT = 7;\n");
        }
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

    if name == GEOMETRY {
        return check_geometry(&module, &src, has);
    }
    if matches!(name, SOL_LEAVES | SOL_DEPTH | SEA_VERTEX | SEA_DEPTH)
        && !module
            .entry_points
            .iter()
            .any(|e| e.stage == naga::ShaderStage::Vertex && e.name == "vertex")
    {
        return Err("missing vertex entry point".into());
    }
    if matches!(name, SEA_VERTEX | SEA_DEPTH) {
        let heights = module
            .entry_points
            .iter()
            .flat_map(|e| e.function.expressions.iter())
            .filter(|(_, e)| {
                matches!(e,naga::Expression::CallResult(h)
                if module.functions[*h].name.as_deref().is_some_and(|n| n.ends_with("heave")))
            })
            .count();
        let expected = 1 + usize::from(name == SEA_DEPTH && has("MOTION_VECTOR_PREPASS"));
        if heights != expected {
            return Err(format!(
                "expected {expected} water displacements, found {heights}"
            ));
        }
    }
    if !matches!(name, SOL_DEPTH | SEA_VERTEX | SEA_DEPTH)
        && !module
            .entry_points
            .iter()
            .any(|e| e.stage == naga::ShaderStage::Fragment && e.name == "fragment")
    {
        return Err("missing fragment entry point".into());
    }
    // Verify the specialization actually covers the intended branches.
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
        SOL_GLOBE => (
            &[0, 1, 2, 3, 4, 5, 6],
            4,
            &[
                "center_radius",
                "inverse_spin",
                "sun",
                "air",
                "shape",
                "approach",
                "occultor",
                "solar_disc",
            ],
        ),
        SOL_SKY => (
            &[0, 1, 2, 3, 4],
            4,
            &[
                "sun",
                "horizon",
                "zenith",
                "weather",
                "layers",
                "optical",
                "inverse",
                "planets",
                "sidereal",
                "occultor",
                "solar_disc",
            ],
        ),
        SOL_CLOUDS => (
            &[0, 1, 2, 3, 4],
            0,
            &[
                "shell",
                "shape",
                "sun",
                "direct",
                "dusk",
                "ambient",
                "horizon",
                "rotation",
                "wind",
                "circulation",
                "jump",
                "to_hull",
                "sampling",
                "optics",
                "occultor",
                "solar_disc",
            ],
        ),
        SOL_GROUND => (
            &[101, 102, 103, 104, 105],
            105,
            &[
                "surface",
                "spin",
                "waves",
                "shore",
                "water",
                "incoming",
                "next_water",
            ],
        ),
        SOL_LEAVES => (&[101, 102, 103, 104, 105], 101, &[]),
        SEA_DEPTH | SEA_VERTEX => (&[106], 106, &[]),
        SOL_DEPTH => (&[101, 103], 101, &[]),
        SOL_ENTRY => (&[0], 0, &["state", "tint", "ions", "axis", "cross"]),
        SOL_CABIN => (&[101], 101, &[]),
        SOL_SEA => (&[101, 102, 103, 104, 105], 103, &[]),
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
            && (matches!(name, PLANET | SOL_GLOBE | SOL_SKY | SOL_CLOUDS | SOL_ENTRY)
                || b.binding >= 101)
        {
            active.push(b.binding);
            if name == SOL_SEA
                && matches!(b.binding, 104 | 105)
                && (var.space != naga::AddressSpace::Uniform
                    || !matches!(
                        module.types[var.ty].inner,
                        naga::TypeInner::Vector {
                            size: naga::VectorSize::Quad,
                            scalar: naga::Scalar::F32,
                        }
                    ))
            {
                return Err(format!("expected sea lighting vec4 at {}", b.binding));
            }
            if (name == SOL_GROUND && matches!(b.binding, 101 | 103 | 104))
                || (name == SOL_LEAVES && b.binding == 104)
            {
                let array = name == SOL_LEAVES || b.binding != 104;
                if !matches!(
                    module.types[var.ty].inner,
                    naga::TypeInner::Image { dim: naga::ImageDimension::D2, arrayed, .. }
                        if arrayed == array
                ) {
                    return Err(format!(
                        "incorrect surface texture view at binding {}",
                        b.binding
                    ));
                }
            }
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
    let single = match name {
        SOL_CABIN | SOL_SEA | SOL_LEAVES | SOL_DEPTH | SEA_VERTEX | SEA_DEPTH => {
            Some(naga::TypeInner::Vector {
                size: naga::VectorSize::Quad,
                scalar: naga::Scalar::F32,
            })
        }
        _ => None,
    };
    if let Some(expected) = single {
        return if uniform == Some(&expected) {
            Ok(())
        } else {
            Err(format!(
                "expected {expected:?} at binding {slot}, found {uniform:?}"
            ))
        };
    }
    let Some(naga::TypeInner::Struct { members, span }) = uniform else {
        return Err(format!("missing uniform struct at binding {slot}"));
    };
    if members.len() != fields.len() {
        return Err(format!("unexpected uniform member count {}", members.len()));
    }
    let mut offset = 0;
    for (member, field) in members.iter().zip(fields) {
        if member.name.as_deref() != Some(*field) || member.offset != offset {
            return Err(format!("expected {field} at uniform offset {offset}"));
        }
        let water = name == SOL_GROUND && matches!(*field, "water" | "next_water");
        let (ty, count) = if water || (name == SOL_SKY && *field == "planets") {
            let naga::TypeInner::Array {
                base,
                size: naga::ArraySize::Constant(length),
                stride: 16,
            } = module.types[member.ty].inner
            else {
                return Err(format!("expected array of {field}"));
            };
            let expected = if water { 8 } else { 9 };
            if length.get() != expected {
                return Err(format!("expected {expected} entries for {field}"));
            }
            (base, length.get())
        } else {
            (member.ty, 1)
        };
        let expected = naga::TypeInner::Vector {
            size: naga::VectorSize::Quad,
            scalar: if water {
                naga::Scalar::U32
            } else {
                naga::Scalar::F32
            },
        };
        if module.types[ty].inner != expected {
            return Err(format!("expected {expected:?} at uniform offset {offset}"));
        }
        offset += 16 * count;
    }
    if *span != offset {
        return Err(format!("expected {offset} byte uniform, got {span}"));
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
