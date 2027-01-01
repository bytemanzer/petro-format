use std::fmt;
use std::path::PathBuf;

use glam::Vec3;
use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::{Cursor, CursorPosContext as _, FromCursor};
use petro_chunked::error::message::{
    DescribeType, FormatDescription, decoding_field, decoding_index, out_of_range_int, typed_chunk,
};
use petro_chunked::error::{ChunkError, ChunkErrorKind, RequireExt, for_each_unanchored_ctx};
use petro_chunked::wireformat::{Bool8, Bool32, OptUsize32, Usize32};
use petro_chunked::{mini_chunk_map, one_of};
use tracing::warn;

use crate::context::ValidatingEmitter;
use crate::ids;

/// Parses the particle emitters chunk contents (`0x0000_0800`).
#[derive(Debug)]
pub(super) struct Emitters {
    pub emitters: Vec<Emitter>,
}

impl FormatDescription for Emitters {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a particle system emitter list"
        } else {
            "Emitters"
        })
    }
}

impl<'b> FromCursor<'b> for Emitters {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let mut emitters = Vec::new();
        while !cursor.is_empty() {
            let idx = emitters.len();
            let ParsedEmitter { index, emitter } =
                cursor.take_chunk_children_ctx(decoding_index(idx), ids::PARTICLE_EMITTER)?;
            if index != idx {
                return Err(ChunkError::new_unanchored(
                    ChunkErrorKind::InvalidValue,
                    format!("emitter at index {idx} reports its own index as {index}"),
                ));
            }
            emitters.push(emitter);
        }

        // Birth and death sub-emitter references can point forwards as well as backwards, so we
        // validate them once all emitters have been decoded.
        for_each_unanchored_ctx(&emitters, ValidatingEmitter, |emitter| {
            if let Some(death) = emitter.death_emitter
                && death >= emitters.len()
            {
                return Err(ChunkError::new_unanchored(
                    ChunkErrorKind::InvalidValue,
                    format!(
                        "emitter death connection target {death} out of range; system has {} emitters",
                        emitters.len()
                    ),
                ));
            }
            if let Some(birth) = emitter.birth_emitter
                && birth >= emitters.len()
            {
                return Err(ChunkError::new_unanchored(
                    ChunkErrorKind::InvalidValue,
                    format!(
                        "emitter birth connection target {birth} out of range; system has {} emitters",
                        emitters.len()
                    ),
                ));
            }
            Ok(())
        })?;

        Ok(Self { emitters })
    }
}

/// A single particle emitter in an [`AloParticles`][crate::particles::AloParticles] system.
#[derive(Debug, Clone)]
pub struct Emitter {
    /// Human-readable editor name of the emitter.
    pub name: String,
    /// Primary color texture for emitted particles, divided into [`Self::total_tiles`] tiles.
    pub color_texture: PathBuf,
    /// Optional secondary texture (used as a bump/normal or depth texture depending on the blend
    /// mode and shader).
    pub secondary_texture: Option<PathBuf>,
    /// Total number of tiles in the square texture grid of [`Self::color_texture`] (and
    /// [`Self::secondary_texture`]).
    ///
    /// Unlike [`Dazzle::num_tiles`][crate::model::skeleton::Dazzle::num_tiles], which stores the
    /// number of tiles along a single axis (`N`), `total_tiles` stores the total 2D tile count
    /// (`N * N`, e.g. `1`, `4`, `16`, or `64`), so each axis has `sqrt(total_tiles)` tiles.
    pub total_tiles: u32,
    /// Rendering blend mode for particles from this emitter.
    pub blend_mode: BlendMode,
    /// Geometric primitive used to render each particle.
    pub primitive_type: PrimitiveType,
    /// If `true`, particles are rendered flat on the XY plane rather than camera-facing
    /// (billboarded).
    pub is_not_billboarded: bool,
    /// If `true`, depth testing is disabled so particles render even behind obstructing geometry.
    pub no_depth_test: bool,
    /// If `true`, overrides [`Self::blend_mode`] with [`BlendMode::Alpha`] and renders heat
    /// distortion particles.
    pub is_heat_particle: bool,

    /// If `true`, particles are emitted in discrete bursts configured by
    /// [`Self::num_particles_per_burst`], [`Self::burst_delay`], and [`Self::num_bursts`]. If
    /// `false`, particles are emitted continuously at [`Self::num_particles_per_second`].
    pub in_bursts: bool,
    /// Number of particles spawned per second when [`Self::in_bursts`] is `false`.
    pub num_particles_per_second: u32,
    /// Number of particles spawned in each burst when [`Self::in_bursts`] is `true`.
    pub num_particles_per_burst: u32,
    /// Delay in seconds between bursts when [`Self::in_bursts`] is `true`.
    pub burst_delay: f32,
    /// Total number of bursts to emit when [`Self::in_bursts`] is `true`, or `0` to keep emitting
    /// bursts until the emitter is removed.
    pub num_bursts: u32,
    /// Delay in seconds after emitter creation before the first particle is emitted.
    pub initial_delay: f32,
    /// Time in seconds after emitter creation at which particle simulation freezes (`0.0` if
    /// simulation does not freeze).
    pub freeze_time: f32,
    /// Time in seconds to pre-simulate immediately upon emitter creation (includes
    /// [`Self::initial_delay`] and [`Self::freeze_time`]).
    pub skip_time: f32,

    /// Maximum lifetime of each emitted particle in seconds.
    pub lifetime: f32,
    /// Random lifetime variance fraction. Each particle's lifetime is sampled uniformly between
    /// `lifetime * (1.0 - randomized_lifetime)` and `lifetime`.
    pub randomized_lifetime: f32,
    /// Random scale variance fraction. Each particle's size is multiplied by a factor sampled
    /// uniformly from `(1.0 - randomized_scale)..=(1.0 + randomized_scale)` upon creation.
    pub randomized_scale: f32,
    /// Random rotation speed variance fraction. Each particle's rotation speed is multiplied by a
    /// factor sampled uniformly from `(1.0 - randomized_rotation)..=(1.0 + randomized_rotation)`.
    pub randomized_rotation: f32,
    /// If `true`, each particle randomly chooses clockwise or counter-clockwise rotation upon
    /// creation; otherwise rotation is always clockwise.
    pub random_rotation_direction: bool,
    /// If `true`, each particle's rotation is fixed upon creation.
    pub fixed_rotation: bool,
    /// RGBA percentage variance added randomly (`[0, 100 * c]` in sRGBA `0..=255`) to each
    /// particle's color upon creation.
    pub randomized_color: [f32; 4],
    /// If `true`, the RGB components of the random color addition are forced equal (grayscale).
    pub randomized_is_grayscale: bool,

    /// Shape from which each particle's initial velocity is sampled.
    pub initial_velocity: SampleShape,
    /// Redundant lifetime sample shape stored in chunk `0x0029` alongside
    /// [`Self::initial_velocity`] and [`Self::initial_position`].
    ///
    /// Well-formed files duplicate [`Self::lifetime`] and [`Self::randomized_lifetime`] here as a
    /// [`SampleShape::Box`] spanning `lifetime * (1.0 - randomized_lifetime)..=lifetime` along
    /// either the X axis (Petroglyph's EaW/FoC exporter convention) or the Y axis (the Petrolution
    /// format specification and community editor convention), with the remaining two axes set to
    /// `0.0`. A small number of early base-game files instead store
    /// `lifetime * (1.0 - randomized_lifetime)..=lifetime * (1.0 + randomized_lifetime)` on X; any
    /// divergence from `lifetime * (1.0 - randomized_lifetime)..=lifetime` logs a warning during
    /// parsing.
    pub initial_lifetime: SampleShape,
    /// Shape from which each particle's initial position offset is sampled.
    pub initial_position: SampleShape,

    /// If `true`, the emitter simulates in its parent's local coordinate system rather than world
    /// space.
    pub link_to_system: bool,
    /// Controls how particles spawn relative to an attached mesh, if any.
    pub emit_mode: EmitMode,
    /// Distance in world units along the mesh surface normal at which particles spawn when
    /// [`Self::emit_mode`] is [`EmitMode::RandomVertex`] or [`EmitMode::RandomPoint`].
    pub emit_offset: f32,
    /// If `true`, emitted particles inherit their parent emitter's velocity scaled by
    /// [`Self::emitter_speed_mult`].
    pub use_emitter_speed_mult: bool,
    /// Multiplier applied to inherited parent velocity when [`Self::use_emitter_speed_mult`] is
    /// `true`.
    pub emitter_speed_mult: f32,
    /// Speed in world units/second towards the emitter's origin.
    pub inward_speed: f32,
    /// Base acceleration vector applied to emitted particles.
    pub acceleration: Vec3,
    /// If `true`, [`Self::acceleration`] is transformed by the emitter's parent orientation rather
    /// than interpreted in world space.
    pub object_space_acceleration: bool,
    /// Radial acceleration in world units/second^2 away from the emitter's origin.
    pub outward_acceleration: f32,
    /// Downward (-Z) world-space acceleration in world units/second^2.
    pub gravity: f32,
    /// If `true`, global wind velocity is added to particle velocity.
    pub affected_by_wind: bool,
    /// If `true` (along with [`Self::affected_by_wind`]), localized scene wind disturbances also
    /// affect particles.
    pub wind_disturbance: bool,
    /// Behavior when a particle collides with the ground.
    pub ground_interaction: GroundInteraction,
    /// Velocity multiplier applied on bounce when [`Self::ground_interaction`] is
    /// [`GroundInteraction::Bounce`].
    pub bounciness: f32,
    /// If `true`, particles stretch backwards along their screen-space velocity vector.
    pub has_tail: bool,
    /// Length scale factor for the particle tail when [`Self::has_tail`] is `true`.
    pub tail_size: f32,

    /// If `true`, particles spawn inside a camera-locked weather cube in front of the camera.
    pub is_weather_particle: bool,
    /// Side length of the weather emission cube when [`Self::is_weather_particle`] is `true`.
    pub weather_cube_size: f32,
    /// Distance in front of the camera to position the weather cube when
    /// [`Self::is_weather_particle`] is `true`.
    pub weather_cube_distance: f32,

    /// Keyframe tracks animating color, alpha, size, tile index, and rotation speed over each
    /// particle's normalized lifetime (`0.0..=1.0`).
    pub tracks: EmitterTracks,

    /// Optional index into [`AloParticles::emitters`][crate::particles::AloParticles::emitters]
    /// of a sub-emitter spawned whenever a particle from this emitter dies.
    pub death_emitter: Option<usize>,
    /// Optional index into [`AloParticles::emitters`][crate::particles::AloParticles::emitters]
    /// of a sub-emitter spawned and attached whenever a particle from this emitter is born.
    pub birth_emitter: Option<usize>,
}

/// Internal wrapper pairing an [`Emitter`] with its self-reported `index` property for list
/// validation.
struct ParsedEmitter {
    index: usize,
    emitter: Emitter,
}

impl FormatDescription for ParsedEmitter {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a particle system emitter"
        } else {
            "Emitter"
        })
    }
}

impl<'b> FromCursor<'b> for ParsedEmitter {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let mut properties = None;
        let mut color_texture = None;
        let mut name = None;
        let mut groups = None;
        let mut tracks = None;
        let mut connections = None;
        let mut secondary_texture = None;

        while !cursor.is_empty() {
            let chunk: Chunk = cursor.take()?;
            match chunk.id() {
                ids::EMITTER_PROPERTIES => chunk.collect_data(&mut properties)?,
                ids::EMITTER_COLOR_TEX => chunk.collect_data(&mut color_texture)?,
                ids::EMITTER_NAME => chunk.collect_data(&mut name)?,
                ids::EMITTER_GROUPS => chunk.collect_chunks(&mut groups)?,
                ids::EMITTER_TRACKS => chunk.collect_chunks(&mut tracks)?,
                ids::EMITTER_CONNECTIONS => chunk.collect_data(&mut connections)?,
                ids::EMITTER_SECONDARY_TEX => chunk.collect_data(&mut secondary_texture)?,
                _ => {
                    return Err(chunk.expected(one_of![
                        typed_chunk::<EmitterProperties>(ids::EMITTER_PROPERTIES),
                        typed_chunk::<EmitterColorTexture>(ids::EMITTER_COLOR_TEX),
                        typed_chunk::<EmitterName>(ids::EMITTER_NAME),
                        typed_chunk::<EmitterGroups>(ids::EMITTER_GROUPS),
                        typed_chunk::<EmitterTracks>(ids::EMITTER_TRACKS),
                        typed_chunk::<EmitterConnections>(ids::EMITTER_CONNECTIONS),
                        typed_chunk::<EmitterSecondaryTexture>(ids::EMITTER_SECONDARY_TEX),
                    ]));
                }
            }
        }

        let pos = cursor.pos();
        let props: EmitterProperties = properties.require_chunk(ids::EMITTER_PROPERTIES, pos)?;
        let EmitterColorTexture(color_texture) =
            color_texture.require_chunk(ids::EMITTER_COLOR_TEX, pos)?;
        let EmitterName(name) = name.require_chunk(ids::EMITTER_NAME, pos)?;
        let groups: EmitterGroups = groups.require_chunk(ids::EMITTER_GROUPS, pos)?;
        let tracks: EmitterTracks = tracks.require_chunk(ids::EMITTER_TRACKS, pos)?;
        let secondary_texture = secondary_texture.map(|t: EmitterSecondaryTexture| t.0);
        let (death_emitter, birth_emitter) = connections
            .map(|c: EmitterConnections| (c.death_emitter, c.birth_emitter))
            .unwrap_or((None, None));

        check_lifetime_shape(&name, props.lifetime, props.randomized_lifetime, groups.lifetime);

        Ok(ParsedEmitter {
            index: props.index,
            emitter: Emitter {
                name,
                color_texture,
                secondary_texture,
                total_tiles: props.total_tiles,
                blend_mode: props.blend_mode,
                primitive_type: props.primitive_type,
                is_not_billboarded: props.is_not_billboarded.unwrap_or(false),
                no_depth_test: props.no_depth_test.unwrap_or(false),
                is_heat_particle: props.is_heat_particle.unwrap_or(false),
                in_bursts: props.in_bursts,
                num_particles_per_second: props.num_particles_per_second,
                num_particles_per_burst: props.num_particles_per_burst,
                burst_delay: props.burst_delay,
                num_bursts: props.num_bursts,
                initial_delay: props.initial_delay,
                freeze_time: props.freeze_time.unwrap_or(0.0),
                skip_time: props.skip_time.unwrap_or(0.0),
                lifetime: props.lifetime,
                randomized_lifetime: props.randomized_lifetime,
                randomized_scale: props.randomized_scale,
                randomized_rotation: props.randomized_rotation,
                random_rotation_direction: props.rotation_direction,
                fixed_rotation: props.fixed_rotation.unwrap_or(false),
                randomized_color: props.randomized_color.unwrap_or([0.0; 4]),
                randomized_is_grayscale: props.randomized_is_grayscale.unwrap_or(false),
                initial_velocity: groups.velocity,
                initial_lifetime: groups.lifetime,
                initial_position: groups.position,
                link_to_system: props.link_to_system,
                emit_mode: props.emit_mode.unwrap_or_default(),
                emit_offset: props.emit_offset.unwrap_or(0.0),
                use_emitter_speed_mult: props.use_emitter_speed_mult.unwrap_or(false),
                emitter_speed_mult: props.emitter_speed_mult,
                inward_speed: props.inward_speed,
                acceleration: props.acceleration,
                object_space_acceleration: props.object_space_acceleration.unwrap_or(false),
                outward_acceleration: props.outward_acceleration,
                gravity: props.gravity,
                affected_by_wind: props.affected_by_wind.unwrap_or(false),
                wind_disturbance: props.wind_disturbance.unwrap_or(false),
                ground_interaction: props.ground_interaction.unwrap_or_default(),
                bounciness: props.bounciness.unwrap_or(1.0),
                has_tail: props.has_tail.unwrap_or(false),
                tail_size: props.tail_size.unwrap_or(0.0),
                is_weather_particle: props.is_weather_particle.unwrap_or(false),
                weather_cube_size: props.weather_cube_size.unwrap_or(500.0),
                weather_cube_distance: props.weather_cube_distance.unwrap_or(0.0),
                tracks,
                death_emitter,
                birth_emitter,
            },
        })
    }
}

struct EmitterName(String);

impl FormatDescription for EmitterName {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the name of a particle emitter"
        } else {
            "EmitterName"
        })
    }
}

impl<'b> FromCursor<'b> for EmitterName {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        Ok(Self(cursor.take_ctx(decoding_field("name"))?))
    }
}

struct EmitterColorTexture(PathBuf);

impl FormatDescription for EmitterColorTexture {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the color texture of a particle emitter"
        } else {
            "EmitterColorTexture"
        })
    }
}

impl<'b> FromCursor<'b> for EmitterColorTexture {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        Ok(Self(cursor.take_ctx(decoding_field("color_texture"))?))
    }
}

struct EmitterSecondaryTexture(PathBuf);

impl FormatDescription for EmitterSecondaryTexture {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the secondary texture of a particle emitter"
        } else {
            "EmitterSecondaryTexture"
        })
    }
}

impl<'b> FromCursor<'b> for EmitterSecondaryTexture {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        Ok(Self(cursor.take_ctx(decoding_field("secondary_texture"))?))
    }
}

mini_chunk_map! {
    struct EmitterProperties("particle emitter properties") {
        blend_mode: required(ids::EMITTER_PROP_BLEND_MODE) BlendMode,
        primitive_type: required(ids::EMITTER_PROP_PRIMITIVE_TYPE) PrimitiveType,
        _unused1: optional(ids::EMITTER_PROP_UNUSED1) [u8; 4],
        in_bursts: required(ids::EMITTER_PROP_IN_BURSTS) bool as Bool8,
        link_to_system: required(ids::EMITTER_PROP_LINK_TO_SYSTEM) bool as Bool8,
        inward_speed: required(ids::EMITTER_PROP_INWARD_SPEED) f32,
        acceleration: required(ids::EMITTER_PROP_ACCELERATION) Vec3,
        outward_acceleration: required(ids::EMITTER_PROP_OUTWARD_ACCELERATION) f32,
        gravity: required(ids::EMITTER_PROP_GRAVITY) f32,
        lifetime: required(ids::EMITTER_PROP_LIFETIME) f32,
        total_tiles: required(ids::EMITTER_PROP_TOTAL_TILES) u32,
        _unused2: optional(ids::EMITTER_PROP_UNUSED2) [u8; 4],
        randomized_scale: required(ids::EMITTER_PROP_RANDOMIZED_SCALE) f32,
        randomized_lifetime: required(ids::EMITTER_PROP_RANDOMIZED_LIFETIME) f32,
        index: required(ids::EMITTER_PROP_INDEX) usize as Usize32,
        _unused3: optional(ids::EMITTER_PROP_UNUSED3) u8,
        randomized_rotation: required(ids::EMITTER_PROP_RANDOMIZED_ROTATION) f32,
        rotation_direction: required(ids::EMITTER_PROP_ROTATION_DIRECTION) bool as Bool8,
        initial_delay: required(ids::EMITTER_PROP_INITIAL_DELAY) f32,
        burst_delay: required(ids::EMITTER_PROP_BURST_DELAY) f32,
        num_particles_per_burst: required(ids::EMITTER_PROP_NUM_PARTICLES_PER_BURST) u32,
        num_bursts: required(ids::EMITTER_PROP_NUM_BURSTS) u32,
        emitter_speed_mult: required(ids::EMITTER_PROP_EMITTER_SPEED_MULT) f32,
        num_particles_per_second: required(ids::EMITTER_PROP_NUM_PARTICLES_PER_SECOND) u32,
        _unused4: optional(ids::EMITTER_PROP_UNUSED4) u8,
        randomized_color: optional(ids::EMITTER_PROP_RANDOMIZED_COLOR) [f32; 4],
        randomized_is_grayscale: optional(ids::EMITTER_PROP_RANDOMIZED_IS_GRAYSCALE) bool as Bool8,
        is_not_billboarded: optional(ids::EMITTER_PROP_IS_NOT_BILLBOARDED) bool as Bool8,
        ground_interaction: optional(ids::EMITTER_PROP_GROUND_INTERACTION) GroundInteraction,
        bounciness: optional(ids::EMITTER_PROP_BOUNCINESS) f32,
        affected_by_wind: optional(ids::EMITTER_PROP_AFFECTED_BY_WIND) bool as Bool8,
        freeze_time: optional(ids::EMITTER_PROP_FREEZE_TIME) f32,
        skip_time: optional(ids::EMITTER_PROP_SKIP_TIME) f32,
        emit_mode: optional(ids::EMITTER_PROP_EMIT_MODE) EmitMode,
        object_space_acceleration: optional(ids::EMITTER_PROP_OBJECT_SPACE_ACCELERATION) bool as Bool8,
        is_heat_particle: optional(ids::EMITTER_PROP_IS_HEAT_PARTICLE) bool as Bool8,
        emit_offset: optional(ids::EMITTER_PROP_EMIT_OFFSET) f32,
        is_weather_particle: optional(ids::EMITTER_PROP_IS_WEATHER_PARTICLE) bool as Bool8,
        weather_cube_size: optional(ids::EMITTER_PROP_WEATHER_CUBE_SIZE) f32,
        _unused5: optional(ids::EMITTER_PROP_UNUSED5) [u8; 4],
        _unused6: optional(ids::EMITTER_PROP_UNUSED6) [u8; 4],
        has_tail: optional(ids::EMITTER_PROP_HAS_TAIL) bool as Bool8,
        tail_size: optional(ids::EMITTER_PROP_TAIL_SIZE) f32,
        use_emitter_speed_mult: optional(ids::EMITTER_PROP_USE_EMITTER_SPEED_MULT) bool as Bool8,
        wind_disturbance: optional(ids::EMITTER_PROP_WIND_DISTURBANCE) bool as Bool8,
        no_depth_test: optional(ids::EMITTER_PROP_NO_DEPTH_TEST) bool as Bool8,
        weather_cube_distance: optional(ids::EMITTER_PROP_WEATHER_CUBE_DISTANCE) f32,
        fixed_rotation: optional(ids::EMITTER_PROP_FIXED_ROTATION) bool as Bool8,
        _unused7: optional(ids::EMITTER_PROP_UNUSED7) [u8; 4],
    }

    struct EmitterConnections("emitter birth and death connections") {
        death_emitter: required(ids::EMITTER_CONN_DEATH) Option<usize> as OptUsize32,
        birth_emitter: required(ids::EMITTER_CONN_BIRTH) Option<usize> as OptUsize32,
    }
}

/// Rendering blend mode for particles emitted by an [`Emitter`].
///
/// Note: if [`Emitter::is_heat_particle`] is `true`, the engine overrides the blend mode with
/// [`BlendMode::Alpha`].
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum BlendMode {
    /// Opaque rendering without blending.
    Opaque = 0,
    /// Additive color blending.
    Additive = 1,
    /// Standard alpha blending.
    Alpha = 2,
    /// Multiplicative (modulate) blending.
    Modulate = 3,
    /// Soft depth-sprite additive blending.
    DepthSpriteAdditive = 4,
    /// Soft depth-sprite alpha blending.
    DepthSpriteAlpha = 5,
    /// Soft depth-sprite multiplicative blending.
    DepthSpriteModulate = 6,
    /// Lit diffuse alpha blending.
    DiffuseAlpha = 7,
    /// Stencil darken blending.
    StencilDarken = 8,
    /// Stencil darken with blur.
    StencilDarkenBlur = 9,
    /// Heat refraction/distortion shader.
    Heat = 10,
    /// Bump-mapped particle alpha blending.
    ParticleBumpAlpha = 11,
    /// Bump-mapped decal alpha blending.
    DecalBumpAlpha = 12,
    /// Alpha blending with scanline effect.
    AlphaScanlines = 13,
}

impl FormatDescription for BlendMode {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a 32-bit particle blend mode id"
        } else {
            "BlendMode"
        })
    }
}

impl<'b> FromCursor<'b> for BlendMode {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let mode: u32 = cursor.take_ctx("decoding blend mode")?;
        match mode {
            0 => Ok(Self::Opaque),
            1 => Ok(Self::Additive),
            2 => Ok(Self::Alpha),
            3 => Ok(Self::Modulate),
            4 => Ok(Self::DepthSpriteAdditive),
            5 => Ok(Self::DepthSpriteAlpha),
            6 => Ok(Self::DepthSpriteModulate),
            7 => Ok(Self::DiffuseAlpha),
            8 => Ok(Self::StencilDarken),
            9 => Ok(Self::StencilDarkenBlur),
            10 => Ok(Self::Heat),
            11 => Ok(Self::ParticleBumpAlpha),
            12 => Ok(Self::DecalBumpAlpha),
            13 => Ok(Self::AlphaScanlines),
            _ => Err(ChunkError::new(
                ChunkErrorKind::InvalidValue,
                format!("unrecognized particle blend mode {mode}"),
                pos,
            )),
        }
    }
}

/// Geometric primitive used to render each particle sprite.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum PrimitiveType {
    /// Render each particle using a single triangle.
    Triangles = 0,
    /// Render each particle using a quad.
    Quads = 1,
}

impl FormatDescription for PrimitiveType {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a 32-bit particle primitive type id"
        } else {
            "PrimitiveType"
        })
    }
}

impl<'b> FromCursor<'b> for PrimitiveType {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let prim: u32 = cursor.take_ctx("decoding primitive type")?;
        match prim {
            0 => Ok(Self::Triangles),
            1 => Ok(Self::Quads),
            _ => Err(ChunkError::new(
                ChunkErrorKind::InvalidValue,
                format!("unrecognized particle primitive type {prim}"),
                pos,
            )),
        }
    }
}

/// Behavior when a particle hits the ground plane.
#[derive(Debug, Default, Copy, Clone, PartialEq, Eq, Hash)]
pub enum GroundInteraction {
    /// Ground is ignored.
    #[default]
    None = 0,
    /// Particle is immediately destroyed upon hitting the ground.
    Die = 1,
    /// Particle bounces off the ground, multiplying its speed by [`Emitter::bounciness`].
    Bounce = 2,
    /// Particle stops moving upon hitting the ground.
    Stop = 3,
}

impl FormatDescription for GroundInteraction {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a 32-bit particle ground interaction mode"
        } else {
            "GroundInteraction"
        })
    }
}

impl<'b> FromCursor<'b> for GroundInteraction {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let mode: u32 = cursor.take_ctx("decoding ground interaction")?;
        match mode {
            0 => Ok(Self::None),
            1 => Ok(Self::Die),
            2 => Ok(Self::Bounce),
            3 => Ok(Self::Stop),
            _ => Err(ChunkError::new(
                ChunkErrorKind::InvalidValue,
                format!("unrecognized particle ground interaction {mode}"),
                pos,
            )),
        }
    }
}

/// How an [`Emitter`] spawns particles relative to a mesh it is attached to.
#[derive(Debug, Default, Copy, Clone, PartialEq, Eq, Hash)]
pub enum EmitMode {
    /// Ignore any attached mesh and emit relative to the emitter's origin.
    #[default]
    None = 0,
    /// Emit from a randomly selected vertex of the attached mesh, offset along the vertex normal by
    /// [`Emitter::emit_offset`].
    RandomVertex = 1,
    /// Emit from a randomly selected surface point on the attached mesh, offset along the surface
    /// normal by [`Emitter::emit_offset`].
    RandomPoint = 2,
    /// Emit simultaneously from every vertex of the attached mesh.
    AllVertices = 3,
}

impl FormatDescription for EmitMode {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a 32-bit particle mesh emit mode"
        } else {
            "EmitMode"
        })
    }
}

impl<'b> FromCursor<'b> for EmitMode {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let mode: u32 = cursor.take_ctx("decoding emit mode")?;
        match mode {
            0 => Ok(Self::None),
            1 => Ok(Self::RandomVertex),
            2 => Ok(Self::RandomPoint),
            3 => Ok(Self::AllVertices),
            _ => Err(ChunkError::new(
                ChunkErrorKind::InvalidValue,
                format!("unrecognized particle emit mode {mode}"),
                pos,
            )),
        }
    }
}

/// Parses chunk `0x0000_0029` containing initial velocity, (redundant) lifetime, and initial
/// position sample shapes.
struct EmitterGroups {
    velocity: SampleShape,
    lifetime: SampleShape,
    position: SampleShape,
}

impl FormatDescription for EmitterGroups {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "particle emitter initial sample shapes"
        } else {
            "EmitterGroups"
        })
    }
}

impl<'b> FromCursor<'b> for EmitterGroups {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let EmitterGroupChunk(velocity) =
            cursor.take_chunk_children_ctx(decoding_field("velocity"), ids::EMITTER_GROUP)?;
        let EmitterGroupChunk(lifetime) =
            cursor.take_chunk_children_ctx(decoding_field("lifetime"), ids::EMITTER_GROUP)?;
        let EmitterGroupChunk(position) =
            cursor.take_chunk_children_ctx(decoding_field("position"), ids::EMITTER_GROUP)?;
        Ok(Self { velocity, lifetime, position })
    }
}

/// Logs a warning if an emitter's redundant `initial_lifetime` sample shape does not match the
/// `lifetime * (1.0 - randomized_lifetime)..=lifetime` box derived from `EmitterProperties`
/// (accepting either the Petroglyph X-axis convention or the Petrolution Y-axis convention).
fn check_lifetime_shape(
    emitter_name: &str,
    lifetime: f32,
    randomized_lifetime: f32,
    shape: SampleShape,
) {
    let raw_lo = lifetime * (1.0 - randomized_lifetime);
    let expected_lo = raw_lo.min(lifetime);
    let expected_hi = raw_lo.max(lifetime);
    let tol = 1e-5 * lifetime.abs().max(1.0);

    let matches = match shape {
        SampleShape::Box { min, max } => {
            let matches_x = (min.x - expected_lo).abs() <= tol
                && (max.x - expected_hi).abs() <= tol
                && min.y.abs() <= tol
                && max.y.abs() <= tol
                && min.z.abs() <= tol
                && max.z.abs() <= tol;
            let matches_y = (min.y - expected_lo).abs() <= tol
                && (max.y - expected_hi).abs() <= tol
                && min.x.abs() <= tol
                && max.x.abs() <= tol
                && min.z.abs() <= tol
                && max.z.abs() <= tol;
            matches_x || matches_y
        }
        _ => false,
    };

    if !matches {
        warn!(
            "emitter {emitter_name:?} has inconsistent redundant lifetime sample shape {shape:?} \
            for lifetime={lifetime}, randomized_lifetime={randomized_lifetime} \
            (expected Box spanning {expected_lo}..={expected_hi} on X or Y)"
        );
    }
}

/// Container chunk `0x0000_1100` wrapping a single `0x0000_1101` sample shape data block.
struct EmitterGroupChunk(SampleShape);

impl FormatDescription for EmitterGroupChunk {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a particle emitter sample shape container"
        } else {
            "EmitterGroup"
        })
    }
}

impl<'b> FromCursor<'b> for EmitterGroupChunk {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let shape = cursor.take_chunk_data(ids::EMITTER_GROUP_DATA)?;
        Ok(Self(shape))
    }
}

/// A 3D spatial shape from which a particle's initial velocity or position is sampled.
#[derive(Debug, Copy, Clone, PartialEq)]
pub enum SampleShape {
    /// Always evaluates to a fixed 3D point/vector.
    Point(Vec3),
    /// Uniformly samples a point inside an axis-aligned box from `min` to `max`.
    Box {
        /// Lower corner of the box (`min <= max` component-wise).
        min: Vec3,
        /// Upper corner of the box.
        max: Vec3,
    },
    /// Uniformly samples a point inside a cube centered at the origin with side length
    /// `side_length`.
    Cube {
        /// Side length of the cube.
        side_length: f32,
    },
    /// Uniformly samples a point inside (or on the surface of) a sphere centered at the origin.
    Sphere {
        /// Radius of the sphere.
        radius: f32,
        /// If `true`, points are chosen on the sphere's surface rather than throughout its volume.
        surface_only: bool,
    },
    /// Uniformly samples a point inside (or on the curved lateral surface of) a cylinder whose
    /// bottom circle is centered at the origin (`z` in `0.0..=height`).
    Cylinder {
        /// Radius of the cylinder.
        radius: f32,
        /// Height of the cylinder along +Z.
        height: f32,
        /// If `true`, points are chosen on the curved surface of the cylinder rather than
        /// throughout its volume.
        surface_only: bool,
    },
}

impl FormatDescription for SampleShape {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a particle emitter 3D sample shape"
        } else {
            "SampleShape"
        })
    }
}

impl<'b> FromCursor<'b> for SampleShape {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let type_pos = cursor.pos();
        let shape_type: u32 = cursor.take_ctx(decoding_field("shape_type"))?;
        let raw_min: Vec3 = cursor.take_ctx(decoding_field("min"))?;
        let raw_max: Vec3 = cursor.take_ctx(decoding_field("max"))?;
        let side_length: f32 = cursor.take_ctx(decoding_field("side_length"))?;
        let sphere_radius: f32 = cursor.take_ctx(decoding_field("sphere_radius"))?;
        let Bool32(sphere_surface) = cursor.take_ctx(decoding_field("sphere_surface"))?;
        let cylinder_radius: f32 = cursor.take_ctx(decoding_field("cylinder_radius"))?;
        let Bool32(cylinder_surface) = cursor.take_ctx(decoding_field("cylinder_surface"))?;
        let cylinder_height: f32 = cursor.take_ctx(decoding_field("cylinder_height"))?;
        let point: Vec3 = cursor.take_ctx(decoding_field("point"))?;

        match shape_type {
            0 => Ok(Self::Point(point)),
            1 => Ok(Self::Box {
                min: raw_min.min(raw_max),
                max: raw_min.max(raw_max),
            }),
            2 => Ok(Self::Cube { side_length }),
            3 => Ok(Self::Sphere {
                radius: sphere_radius,
                surface_only: sphere_surface,
            }),
            4 => Ok(Self::Cylinder {
                radius: cylinder_radius,
                height: cylinder_height,
                surface_only: cylinder_surface,
            }),
            _ => Err(ChunkError::new(
                ChunkErrorKind::InvalidValue,
                format!("unrecognized emitter sample shape type {shape_type}"),
                type_pos,
            )),
        }
    }
}

/// Seven keyframe tracks animating a particle's visual properties over its normalized lifetime
/// (`0.0..=1.0`).
#[derive(Debug, Clone)]
pub struct EmitterTracks {
    /// Red color channel (`0..=255`).
    pub red: Track<u8>,
    /// Green color channel (`0..=255`).
    pub green: Track<u8>,
    /// Blue color channel (`0..=255`).
    pub blue: Track<u8>,
    /// Alpha opacity channel (`0..=255`).
    pub alpha: Track<u8>,
    /// Particle size in world units.
    pub size: Track<f32>,
    /// Linear tile index (`0..total_tiles`) within the emitter's square texture grid; see
    /// [`Emitter::total_tiles`].
    pub tile_idx: Track<f32>,
    /// Particle rotation speed in radians/second.
    pub rotation_speed: Track<f32>,
}

impl FormatDescription for EmitterTracks {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the seven keyframe tracks of a particle emitter"
        } else {
            "EmitterTracks"
        })
    }
}

impl<'b> FromCursor<'b> for EmitterTracks {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let red = cursor.take_ctx(decoding_field("red"))?;
        let green = cursor.take_ctx(decoding_field("green"))?;
        let blue = cursor.take_ctx(decoding_field("blue"))?;
        let alpha = cursor.take_ctx(decoding_field("alpha"))?;
        let size = cursor.take_ctx(decoding_field("size"))?;
        let tile_idx = cursor.take_ctx(decoding_field("tile_idx"))?;
        let rotation_speed = cursor.take_ctx(decoding_field("rotation_speed"))?;
        Ok(Self {
            red,
            green,
            blue,
            alpha,
            size,
            tile_idx,
            rotation_speed,
        })
    }
}

/// A 1D keyframe curve defining a particle property over normalized particle lifetime
/// (`t` in `0.0..=1.0`).
#[derive(Debug, Clone)]
pub struct Track<T> {
    /// Interpolation function applied between adjacent keyframes.
    pub interpolation: TrackInterpolation,
    /// Keyframes sorted in non-decreasing [`TrackKey::time`] order (`0.0..=1.0`).
    ///
    /// When loaded by `petro-alo`, `keys` always contains at least two elements, with the first
    /// element at `time == 0.0` and the last element at `time == 1.0` (flattened from the track's
    /// start/end bounds and intermediate key list, then stably sorted by timestamp).
    ///
    /// Note that timestamps are non-decreasing (`<=`), not strictly increasing (`<`): adjacent keys
    /// may share the same timestamp (including at `0.0` or `1.0`) to represent instant step
    /// transitions.
    pub keys: Vec<TrackKey<T>>,
}

impl<T: DescribeType> FormatDescription for Track<T> {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        if f.alternate() {
            write!(f, "a {} keyframe track", T::describe())
        } else {
            write!(f, "Track<{}>", T::describe())
        }
    }
}

impl<T> Track<T> {
    fn take_data_and_finish<'b>(
        cursor: &mut Cursor<'b>,
        first: T,
        last: T,
        interpolation: TrackInterpolation,
    ) -> Result<Self, ChunkError>
    where
        TrackKey<T>: FromCursor<'b>,
    {
        let chunk: Chunk = cursor.take()?;
        let keys = chunk.expect_data_with(ids::EMITTER_TRACK_DATA, "TrackData", |cursor| {
            // Each intermediate key mini-chunk is 10 bytes (2-byte mini-chunk header + 8-byte
            // TrackKey), plus the start and end keys at t = 0.0 and t = 1.0.
            let mut keys = Vec::with_capacity(cursor.len() / 10 + 2);
            keys.push(TrackKey { time: 0.0, value: first });
            while !cursor.is_empty() {
                let idx = keys.len() - 1;
                keys.push(cursor.take_mini_chunk_ctx(decoding_index(idx), ids::TRACK_DATA_KEY)?);
            }
            keys.push(TrackKey { time: 1.0, value: last });
            keys.sort_by(|a, b| a.time.total_cmp(&b.time));
            Ok(keys)
        })?;
        Ok(Self { interpolation, keys })
    }
}

impl<'b> FromCursor<'b> for Track<u8> {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let ByteTrackProps { first, last, interpolation } =
            cursor.take_chunk_data(ids::EMITTER_TRACK_PROPERTIES)?;
        Self::take_data_and_finish(cursor, first, last, interpolation)
    }
}

impl<'b> FromCursor<'b> for Track<f32> {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let FloatTrackProps { first, last, interpolation } =
            cursor.take_chunk_data(ids::EMITTER_TRACK_PROPERTIES)?;
        Self::take_data_and_finish(cursor, first, last, interpolation)
    }
}

/// A keyframe in a [`Track`].
///
/// On the wire, intermediate keyframes in track data mini-chunks (`0x05`) store `value` followed by
/// `time` (`f32`). For [`Track<u8>`] color/alpha tracks, `value` is widened to a 32-bit unsigned
/// integer (`0..=255`) in those mini-chunks (whereas the track's start and end bounds in track
/// properties chunk `0x0000_0000` are stored as 1-byte `u8` mini-chunks without timestamps).
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct TrackKey<T> {
    /// Normalized time along the particle's lifetime (`0.0..=1.0`).
    pub time: f32,
    /// Property value at `time`.
    pub value: T,
}

/// Wire helper for a normalized keyframe timestamp in `0.0..=1.0`, canonicalizing `-0.0` to `+0.0`.
struct TrackTime(f32);

impl FormatDescription for TrackTime {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a normalized track timestamp in 0.0..=1.0"
        } else {
            "TrackTime"
        })
    }
}

impl<'b> FromCursor<'b> for TrackTime {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let bytes = cursor.take_array().wrong_len_for::<Self>()?;
        let time = f32::from_le_bytes(*bytes);
        if !(0.0..=1.0).contains(&time) {
            return Err(ChunkError::new(
                ChunkErrorKind::InvalidValue,
                format!("track keyframe time {time} out of 0.0..=1.0 range"),
                pos,
            ));
        }
        // Canonicalize -0.0 to +0.0 so `f32::total_cmp` never orders an intermediate -0.0 key
        // before the track's initial key at +0.0.
        Ok(Self(if time == 0.0 { 0.0 } else { time }))
    }
}

impl FormatDescription for TrackKey<f32> {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a float track keyframe"
        } else {
            "TrackKey<f32>"
        })
    }
}

impl<'b> FromCursor<'b> for TrackKey<f32> {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let value = cursor.take_ctx(decoding_field("value"))?;
        let TrackTime(time) = cursor.take_ctx(decoding_field("time"))?;
        Ok(Self { time, value })
    }
}

impl FormatDescription for TrackKey<u8> {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "an 8-bit color track keyframe"
        } else {
            "TrackKey<u8>"
        })
    }
}

/// Decodes an 8-bit track keyframe from a track data mini-chunk, where the `u8` value is packed as
/// a 32-bit `u32` (`0..=255`) followed by the `f32` timestamp.
impl<'b> FromCursor<'b> for TrackKey<u8> {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let value = cursor.take_with_ctx(decoding_field("value"), |cursor| {
            let val_pos = cursor.pos();
            let raw_value: u32 = cursor.take()?;
            u8::try_from(raw_value).map_err(|_| {
                ChunkError::new(
                    ChunkErrorKind::InvalidValue,
                    out_of_range_int::<u8, u32>(raw_value),
                    val_pos,
                )
            })
        })?;
        let TrackTime(time) = cursor.take_ctx(decoding_field("time"))?;
        Ok(Self { time, value })
    }
}

/// Interpolation mode used between keyframes of a [`Track`].
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum TrackInterpolation {
    /// Linear interpolation between adjacent keys.
    Linear = 0,
    /// Smooth cosine interpolation: `(1 - cos(pi * t)) / 2`.
    Cosine = 1,
    /// Constant step value holding the previous key until the next key's timestamp.
    Step = 2,
}

impl FormatDescription for TrackInterpolation {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a 32-bit track interpolation mode"
        } else {
            "TrackInterpolation"
        })
    }
}

impl<'b> FromCursor<'b> for TrackInterpolation {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let interp: u32 = cursor.take_ctx("decoding track interpolation")?;
        match interp {
            0 => Ok(Self::Linear),
            1 => Ok(Self::Cosine),
            2 => Ok(Self::Step),
            _ => Err(ChunkError::new(
                ChunkErrorKind::InvalidValue,
                format!("unrecognized track interpolation mode {interp}"),
                pos,
            )),
        }
    }
}

mini_chunk_map! {
    struct ByteTrackProps("8-bit track bounds and interpolation") {
        first: required(ids::TRACK_PROP_FIRST_KEY) u8,
        last: required(ids::TRACK_PROP_LAST_KEY) u8,
        interpolation: required(ids::TRACK_PROP_INTERPOLATION) TrackInterpolation,
    }

    struct FloatTrackProps("float track bounds and interpolation") {
        first: required(ids::TRACK_PROP_FIRST_KEY) f32,
        last: required(ids::TRACK_PROP_LAST_KEY) f32,
        interpolation: required(ids::TRACK_PROP_INTERPOLATION) TrackInterpolation,
    }
}
