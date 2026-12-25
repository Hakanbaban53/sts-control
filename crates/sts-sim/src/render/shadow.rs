//! The sun and its shadow. three-d's own shadow is coarse and jagged and knows nothing of holes in the sheet; both are handled here.

use three_d::*;

/// Long side of the shadow map (pixels).
const MAP_SIZE: f32 = 4096.0;

pub struct Sun {
    color: Vec3,
    dir: Vec3,
    camera: Camera,
    map_texture: DepthTexture2D,
    /// How many metres of the scene one pixel of the map covers.
    step: f32,
}

impl Sun {
    /// `bbox`: where everything that casts a shadow can go. The map is fitted to it once, so shadow edges do not shimmer while the gantry moves.
    pub fn new(c: &Context, intensity: f32, color: Srgba, dir: Vec3, bbox: AxisAlignedBoundingBox) -> Self {
        let dir = dir.normalize();
        let up = Vec3::unit_x().cross(dir).normalize();
        let middle = bbox.center();
        let half = |axis: Vec3| (bbox.max() - middle).dot(axis.map(f32::abs)) + 0.02;
        let (width, length, depth) = (half(dir.cross(up)), half(up), half(dir));
        let step = 2.0 * width.max(length) / MAP_SIZE;
        let [w, h] = [width, length].map(|v| (2.0 * v / step).round().max(1.0) as u32);
        Self {
            color: color.to_linear_srgb().truncate() * intensity,
            dir,
            camera: Camera::new_orthographic(Viewport::new_at_origo(w, h), middle, middle + dir, up, 2.0 * length, -depth, depth),
            map_texture: DepthTexture2D::new::<f32>(c, w, h, Wrapping::ClampToEdge, Wrapping::ClampToEdge),
            step,
        }
    }

    /// Draws the map again. With `texture`, its empty places let light through.
    pub fn shade<'a>(&mut self, c: &Context, casters: impl IntoIterator<Item = (&'a dyn Geometry, Option<Texture2DRef>)>) {
        let target = self.map_texture.as_depth_target();
        let _ = target.clear(ClearState::default()).write::<RendererError>(|| casters.into_iter().try_for_each(|(g, texture)| render_with_material(c, &self.camera, g, DepthOnly(texture), &[])));
    }
}

impl Light for Sun {
    fn shader_source(&self, i: u32) -> String {
        include_str!("shadow.frag").replace("{i}", &i.to_string())
    }
    fn use_uniforms(&self, p: &Program, i: u32) {
        let half = Mat4::from_translation(vec3(0.5, 0.5, 0.5)) * Mat4::from_scale(0.5);
        p.use_depth_texture(&format!("shadowMap{i}"), &self.map_texture);
        p.use_uniform(&format!("toMap{i}"), half * self.camera.projection() * self.camera.view());
        p.use_uniform(&format!("texelStep{i}"), self.step);
        p.use_uniform(&format!("sunColor{i}"), self.color);
        p.use_uniform(&format!("sunDir{i}"), self.dir);
    }
    fn id(&self) -> LightId {
        LightId(1)
    }
}

/// Writes depth only.
struct DepthOnly(Option<Texture2DRef>);

impl Material for DepthOnly {
    fn fragment_shader_source(&self, _: &[&dyn Light]) -> String {
        match self.0 {
            Some(_) => "uniform sampler2D cutout; in vec2 uvs; void main() { if (texture(cutout, uvs).a < 0.5) discard; }",
            None => "void main() {}",
        }
        .into()
    }
    fn id(&self) -> EffectMaterialId {
        EffectMaterialId(2 + self.0.is_some() as u16)
    }
    fn use_uniforms(&self, p: &Program, _: &dyn Viewer, _: &[&dyn Light]) {
        if let Some(d) = &self.0 {
            p.use_texture("cutout", d);
        }
    }
    fn render_states(&self) -> RenderStates {
        RenderStates { write_mask: WriteMask::DEPTH, cull: Cull::None, ..Default::default() }
    }
    fn material_type(&self) -> MaterialType {
        MaterialType::Opaque
    }
}
