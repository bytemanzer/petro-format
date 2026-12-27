use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;
use std::process::exit;

use clap::Parser;
use glam::Vec4Swizzles;
use petro_alo::AloFile;
use petro_alo::model::AloModel;
use petro_alo::model::object::Object;
use petro_alo::model::object::light::Light;
use petro_alo::model::object::mesh::{Mesh, Shader, ShaderParam};
use petro_alo::model::skeleton::{Bone, Proxy};
use petro_alo::particles::AloParticles;

#[derive(Parser)]
struct Args {
    /// The ALO files to parse.
    files: Vec<PathBuf>,
}

fn main() {
    tracing_subscriber::fmt::init();
    let args = Args::parse();

    let mut shaders = BTreeMap::new();
    let mut params = BTreeMap::new();
    for file in &args.files {
        let content = std::fs::read(file).unwrap_or_else(|err| {
            eprintln!("failed to read {}: {err:#}", file.display());
            exit(1);
        });
        let alo = AloFile::parse(&content).unwrap_or_else(|err| {
            eprintln!("failed to parse {}: {err:#}", file.display());
            exit(1);
        });
        println!("{}:", file.display());
        match alo {
            AloFile::Model(ref model) => {
                show_model(model, &mut shaders, &mut params, Indent::new(4))
            }
            AloFile::Particles(ref particles) => {
                show_particles(particles, Indent::new(4));
            }
        }
    }
    println!("All discovered shaders");
    for (name, params) in shaders {
        println!("    {name}: {params:?}");
    }
    println!("All discovered shader params");
    for (name, formats) in params {
        println!("    {name}: {formats:?}");
    }
}

fn show_model(
    model: &AloModel,
    shaders: &mut BTreeMap<String, BTreeSet<String>>,
    params: &mut BTreeMap<String, BTreeSet<&'static str>>,
    indent: Indent,
) {
    println!("{indent}Skeleton:");
    show_bones(&model.skeleton, None, indent.bump());
    println!("{indent}Objects:");
    show_objects(&model.objects, &model.skeleton, shaders, params, indent.bump());
}

fn show_particles(particles: &AloParticles, indent: Indent) {
    println!(
        "{indent}Particle System {} (id={}, persist={}):",
        particles.name, particles.id, particles.persist
    );
    let indent = indent.bump();
    for (idx, emitter) in particles.emitters.iter().enumerate() {
        println!(
            "{indent}Emitter {idx: >2} ({}): blend={:?} prim={:?} tex={:?} lifetime={}s",
            emitter.name,
            emitter.blend_mode,
            emitter.primitive_type,
            emitter.color_texture,
            emitter.lifetime,
        );
    }
}

fn show_bones(bones: &[Bone], parent: Option<usize>, indent: Indent) {
    for (idx, bone) in bones.iter().enumerate() {
        if bone.parent == parent {
            println!(
                "{indent}{}: vis={:?} bb={:?} pos={:?}",
                bone.name,
                bone.visibility,
                bone.billboard,
                bone.local_to_global.w_axis.xyz()
            );
            show_proxies(&bone.proxies, indent.bump());
            show_dazzles(&bone.dazzles, indent.bump());
            show_bones(bones, Some(idx), indent.bump());
        }
    }
}

fn show_proxies(proxies: &[Proxy], indent: Indent) {
    for proxy in proxies {
        println!(
            "{indent}Attached: {}, vis={:?}, adsh={}",
            proxy.name, proxy.visibility, proxy.alt_decrease_stay_hidden
        );
    }
}

fn show_dazzles(dazzles: &[petro_alo::model::skeleton::Dazzle], indent: Indent) {
    for dazzle in dazzles {
        println!(
            "{indent}Dazzle: {}, color={:?}, radius={}, tex={:?} ({}/{}), display={:?}, vis={:?}",
            dazzle.name,
            dazzle.color,
            dazzle.radius,
            dazzle.texture,
            dazzle.tile_idx,
            dazzle.num_tiles,
            dazzle.display,
            dazzle.visibility
        );
    }
}

fn show_objects(
    objects: &[Object],
    bones: &[Bone],
    shaders: &mut BTreeMap<String, BTreeSet<String>>,
    params: &mut BTreeMap<String, BTreeSet<&'static str>>,
    indent: Indent,
) {
    for object in objects {
        match object {
            Object::Mesh(mesh) => show_mesh(mesh, bones, shaders, params, indent),
            Object::Light(light) => show_light(light, bones, indent),
        }
    }
}

fn show_mesh(
    mesh: &Mesh,
    bones: &[Bone],
    shaders: &mut BTreeMap<String, BTreeSet<String>>,
    params: &mut BTreeMap<String, BTreeSet<&'static str>>,
    indent: Indent,
) {
    print!("{indent}Mesh {}:", mesh.name);
    if mesh.visibility.is_hidden() {
        print!(" Hidden");
    }
    if mesh.collision_enabled {
        print!(" Collider");
    }
    println!(" [{}]", bones[mesh.parent_bone].name);
    let indent = indent.bump();
    for (idx, submesh) in mesh.submeshes.iter().enumerate() {
        println!("{indent}Submesh {idx: >2}: vertfmt={:?}", submesh.vertex_format);
        show_shader_params(&submesh.shader, shaders, params, indent.bump());
    }
}

fn show_light(light: &Light, bones: &[Bone], indent: Indent) {
    println!(
        "{indent}Light {}: {:?} color={:?} intensity={} [{}]",
        light.name, light.light_type, light.color, light.intensity, bones[light.parent_bone].name
    );
}

fn show_shader_params(
    shader: &Shader,
    shaders: &mut BTreeMap<String, BTreeSet<String>>,
    params: &mut BTreeMap<String, BTreeSet<&'static str>>,
    indent: Indent,
) {
    println!("{indent}Shader {}", shader.name);
    let shader_param_set = shaders.entry(shader.name.clone()).or_default();
    let indent = indent.bump();
    for (name, value) in &shader.params {
        println!("{indent}{}: {:?}", name, value);
        let ty = match value {
            ShaderParam::Int(_) => "Int",
            ShaderParam::Float(_) => "Float",
            ShaderParam::Float3(_) => "Float3",
            ShaderParam::Texture(_) => "Texture",
            ShaderParam::Float4(_) => "Float4",
        };
        shader_param_set.insert(name.clone());
        params.entry(name.clone()).or_default().insert(ty);
    }
}

#[derive(Copy, Clone, Debug)]
struct Indent {
    depth: usize,
}

impl Indent {
    fn new(depth: usize) -> Self {
        Self { depth }
    }

    fn bump(&self) -> Indent {
        Indent { depth: self.depth + 4 }
    }
}

impl fmt::Display for Indent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const SPACE: &str = "                    ";
        for idx in (0..self.depth).step_by(SPACE.len()) {
            let n = (self.depth - idx).min(SPACE.len());
            f.write_str(&SPACE[..n])?;
        }
        Ok(())
    }
}
