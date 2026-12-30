//! Real multi-pass GPU Gaussian frosted-glass backdrop blur using `glow`.
//!
//! When the Settings inner window opens, this callback runs right after the
//! browser UI has finished painting to the OpenGL framebuffer:
//! 1. Copies the rendered browser framebuffer into a texture.
//! 2. Runs a 4-pass separable 9-tap Gaussian blur at quarter resolution.
//! 3. Composites the blurred UI back over the window with a translucent
//!    frosted-glass tint matching the sidebar — so the ENTIRE browser UI behind
//!    Settings is genuinely blurred while Hyprland's wallpaper blur still glows
//!    barely through the frosted surround.

use std::sync::{Arc, Mutex};

use eframe::{
    egui::{self, PaintCallbackInfo, Rect},
    egui_glow::{self, Painter},
    glow::{self, HasContext as _},
};

const VERT_SRC: &str = r#"#version 330 core
out vec2 v_uv;
void main() {
    vec2 pos = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);
    v_uv = pos * 0.5 + 0.5;
    gl_Position = vec4(pos, 0.0, 1.0);
}
"#;

const BLUR_FRAG_SRC: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 frag_color;

uniform sampler2D u_tex;
uniform vec2 u_dir;

void main() {
    vec4 sum = texture(u_tex, v_uv) * 0.2270270270;
    sum += texture(u_tex, v_uv + u_dir * 1.3846153846) * 0.3162162162;
    sum += texture(u_tex, v_uv - u_dir * 1.3846153846) * 0.3162162162;
    sum += texture(u_tex, v_uv + u_dir * 3.2307692308) * 0.0702702703;
    sum += texture(u_tex, v_uv - u_dir * 3.2307692308) * 0.0702702703;
    frag_color = sum;
}
"#;

const COMPOSITE_FRAG_SRC: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 frag_color;

uniform sampler2D u_blurred;
uniform vec2 u_resolution;
uniform float u_radius_px;
uniform vec3 u_tint;
uniform float u_tint_strength;
uniform float u_is_light;

float rounded_box_sdf(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + vec2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}

void main() {
    vec2 px = v_uv * u_resolution;
    vec2 center = u_resolution * 0.5;
    float d = rounded_box_sdf(px - center, center, u_radius_px);
    float mask = 1.0 - smoothstep(-0.75, 0.75, d);
    if (mask <= 0.001) {
        frag_color = vec4(0.0);
        return;
    }

    // Preserve the browser's real alpha using blurred.a so the opaque main panel stays 100%
    // opaque (never see-through to the wallpaper), the glass sidebar stays glass, and sidebar
    // text glyphs don't leave sharp alpha silhouettes over the wallpaper.
    vec4 blurred = texture(u_blurred, v_uv);
    float orig_a = clamp(blurred.a, 0.0, 1.0);

    vec3 ui_rgb = blurred.a > 0.004 ? clamp(blurred.rgb / blurred.a, 0.0, 1.0) : u_tint;
    if (u_is_light < 0.5) {
        float luma = dot(ui_rgb, vec3(0.2126, 0.7152, 0.0722));
        float capped = min(luma, 0.22);
        ui_rgb = mix(vec3(capped), ui_rgb * (capped / max(luma, 0.001)), 0.35);
    }
    vec3 color = mix(ui_rgb, u_tint, u_tint_strength);

    // Subtle frosted glass sheen from top to bottom.
    float sheen = mix(u_is_light > 0.5 ? 0.035 : 0.025, u_is_light > 0.5 ? 0.01 : 0.005, v_uv.y);
    color = clamp(color + vec3(sheen), 0.0, 1.0);

    // Crisp delicate glass rim inside the rounded outer window edge.
    float rim = (1.0 - smoothstep(0.0, 1.35, abs(d + 0.5))) * (u_is_light > 0.5 ? 0.42 : 0.14);
    color = clamp(color + vec3(rim), 0.0, 1.0);

    float out_a = clamp(orig_a, 0.0, 1.0) * mask;
    frag_color = vec4(color * out_a, out_a);
}
"#;

struct GlResources {
    vao: glow::NativeVertexArray,
    blur_program: glow::NativeProgram,
    blur_tex_loc: Option<glow::UniformLocation>,
    blur_dir_loc: Option<glow::UniformLocation>,
    comp_program: glow::NativeProgram,
    comp_tex_loc: Option<glow::UniformLocation>,
    comp_res_loc: Option<glow::UniformLocation>,
    comp_radius_loc: Option<glow::UniformLocation>,
    comp_tint_loc: Option<glow::UniformLocation>,
    comp_tint_strength_loc: Option<glow::UniformLocation>,
    comp_light_loc: Option<glow::UniformLocation>,
    src_tex: glow::NativeTexture,
    tex_a: glow::NativeTexture,
    tex_b: glow::NativeTexture,
    fbo_a: glow::NativeFramebuffer,
    fbo_b: glow::NativeFramebuffer,
    full_size: [i32; 2],
    small_size: [i32; 2],
}

#[derive(Default)]
pub struct BackdropBlurState {
    resources: Option<GlResources>,
    failed: bool,
}

pub type SharedBackdropBlur = Arc<Mutex<BackdropBlurState>>;

pub fn new_shared_blur() -> SharedBackdropBlur {
    Arc::new(Mutex::new(BackdropBlurState::default()))
}

pub fn destroy_blur(shared: &SharedBackdropBlur, gl: &glow::Context) {
    let Ok(mut state) = shared.lock() else {
        return;
    };
    if let Some(res) = state.resources.take() {
        unsafe {
            gl.delete_framebuffer(res.fbo_a);
            gl.delete_framebuffer(res.fbo_b);
            gl.delete_texture(res.src_tex);
            gl.delete_texture(res.tex_a);
            gl.delete_texture(res.tex_b);
            gl.delete_program(res.blur_program);
            gl.delete_program(res.comp_program);
            gl.delete_vertex_array(res.vao);
        }
    }
}

pub fn paint_frosted_backdrop(
    painter: &egui::Painter,
    rect: Rect,
    shared: SharedBackdropBlur,
    window_radius_pts: f32,
    is_light: bool,
) {
    let callback = egui_glow::CallbackFn::new(move |info: PaintCallbackInfo, gl_painter: &Painter| {
        let gl = gl_painter.gl();
        let vp = info.viewport_in_pixels();
        let fw = vp.width_px.max(1);
        let fh = vp.height_px.max(1);
        let radius_px = window_radius_pts * info.pixels_per_point;

        let Ok(mut state) = shared.lock() else {
            return;
        };
        if state.failed {
            return;
        }
        if state.resources.is_none() {
            match unsafe { init_resources(gl) } {
                Ok(res) => state.resources = Some(res),
                Err(err) => {
                    eprintln!("Crow frosted backdrop blur unavailable: {err}");
                    state.failed = true;
                    return;
                }
            }
        }
        let Some(res) = state.resources.as_mut() else {
            return;
        };
        unsafe {
            run_blur_pass(gl, res, [fw, fh], radius_px, is_light);
        }
    });

    painter.add(egui::PaintCallback {
        rect,
        callback: Arc::new(callback),
    });
}

unsafe fn compile_shader(
    gl: &glow::Context,
    shader_type: u32,
    source: &str,
) -> Result<glow::NativeShader, String> {
    let shader = unsafe { gl.create_shader(shader_type)? };
    unsafe {
        gl.shader_source(shader, source);
        gl.compile_shader(shader);
    }
    if !unsafe { gl.get_shader_compile_status(shader) } {
        let log = unsafe { gl.get_shader_info_log(shader) };
        unsafe { gl.delete_shader(shader) };
        return Err(log);
    }
    Ok(shader)
}

unsafe fn link_program(
    gl: &glow::Context,
    vert_src: &str,
    frag_src: &str,
) -> Result<glow::NativeProgram, String> {
    let vert = unsafe { compile_shader(gl, glow::VERTEX_SHADER, vert_src)? };
    let frag = unsafe { compile_shader(gl, glow::FRAGMENT_SHADER, frag_src)? };
    let program = unsafe { gl.create_program()? };
    unsafe {
        gl.attach_shader(program, vert);
        gl.attach_shader(program, frag);
        gl.link_program(program);
        gl.delete_shader(vert);
        gl.delete_shader(frag);
    }
    if !unsafe { gl.get_program_link_status(program) } {
        let log = unsafe { gl.get_program_info_log(program) };
        unsafe { gl.delete_program(program) };
        return Err(log);
    }
    Ok(program)
}

unsafe fn make_texture(gl: &glow::Context) -> Result<glow::NativeTexture, String> {
    let tex = unsafe { gl.create_texture()? };
    unsafe {
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
    }
    Ok(tex)
}

unsafe fn init_resources(gl: &glow::Context) -> Result<GlResources, String> {
    let vao = unsafe { gl.create_vertex_array()? };
    let blur_program = unsafe { link_program(gl, VERT_SRC, BLUR_FRAG_SRC)? };
    let comp_program = unsafe { link_program(gl, VERT_SRC, COMPOSITE_FRAG_SRC)? };

    let src_tex = unsafe { make_texture(gl)? };
    let tex_a = unsafe { make_texture(gl)? };
    let tex_b = unsafe { make_texture(gl)? };
    let fbo_a = unsafe { gl.create_framebuffer()? };
    let fbo_b = unsafe { gl.create_framebuffer()? };

    unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo_a));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(tex_a),
            0,
        );
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo_b));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(tex_b),
            0,
        );
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
    }

    Ok(GlResources {
        vao,
        blur_tex_loc: unsafe { gl.get_uniform_location(blur_program, "u_tex") },
        blur_dir_loc: unsafe { gl.get_uniform_location(blur_program, "u_dir") },
        blur_program,
        comp_tex_loc: unsafe { gl.get_uniform_location(comp_program, "u_blurred") },
        comp_res_loc: unsafe { gl.get_uniform_location(comp_program, "u_resolution") },
        comp_radius_loc: unsafe { gl.get_uniform_location(comp_program, "u_radius_px") },
        comp_tint_loc: unsafe { gl.get_uniform_location(comp_program, "u_tint") },
        comp_tint_strength_loc: unsafe { gl.get_uniform_location(comp_program, "u_tint_strength") },
        comp_light_loc: unsafe { gl.get_uniform_location(comp_program, "u_is_light") },
        comp_program,
        src_tex,
        tex_a,
        tex_b,
        fbo_a,
        fbo_b,
        full_size: [0, 0],
        small_size: [0, 0],
    })
}

unsafe fn run_blur_pass(
    gl: &glow::Context,
    res: &mut GlResources,
    full_size: [i32; 2],
    radius_px: f32,
    is_light: bool,
) {
    let [fw, fh] = full_size;
    let sw = (fw / 4).max(16);
    let sh = (fh / 4).max(16);

    unsafe {
        // Save the framebuffer egui_glow is rendering into (usually default framebuffer 0).
        let prev_fbo = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);

        if res.full_size != full_size {
            gl.bind_texture(glow::TEXTURE_2D, Some(res.src_tex));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                fw,
                fh,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            res.full_size = full_size;
        }
        if res.small_size != [sw, sh] {
            for tex in [res.tex_a, res.tex_b] {
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    sw,
                    sh,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
            }
            res.small_size = [sw, sh];
        }

        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::BLEND);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::CULL_FACE);

        // Copy current rendered browser frame from active framebuffer into src_tex.
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(res.src_tex));
        gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, 0, 0, fw, fh);

        gl.bind_vertex_array(Some(res.vao));
        gl.use_program(Some(res.blur_program));
        gl.uniform_1_i32(res.blur_tex_loc.as_ref(), 0);
        gl.viewport(0, 0, sw, sh);

        let inv_sw = 1.0 / sw as f32;
        let inv_sh = 1.0 / sh as f32;

        // Pass 1: Horizontal tight downsample src_tex -> fbo_a
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(res.fbo_a));
        gl.bind_texture(glow::TEXTURE_2D, Some(res.src_tex));
        gl.uniform_2_f32(res.blur_dir_loc.as_ref(), inv_sw * 1.6, 0.0);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);

        // Pass 2: Vertical tex_a -> fbo_b
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(res.fbo_b));
        gl.bind_texture(glow::TEXTURE_2D, Some(res.tex_a));
        gl.uniform_2_f32(res.blur_dir_loc.as_ref(), 0.0, inv_sh * 1.6);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);

        // Pass 3: Horizontal smooth tex_b -> fbo_a
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(res.fbo_a));
        gl.bind_texture(glow::TEXTURE_2D, Some(res.tex_b));
        gl.uniform_2_f32(res.blur_dir_loc.as_ref(), inv_sw * 2.8, 0.0);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);

        // Pass 4: Vertical smooth tex_a -> fbo_b
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(res.fbo_b));
        gl.bind_texture(glow::TEXTURE_2D, Some(res.tex_a));
        gl.uniform_2_f32(res.blur_dir_loc.as_ref(), 0.0, inv_sh * 2.8);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);

        // Composite frosted blurred browser back over the main window framebuffer, preserving
        // the browser's exact alpha (opaque panel stays opaque, glass sidebar stays glass).
        gl.bind_framebuffer(glow::FRAMEBUFFER, prev_fbo);
        gl.viewport(0, 0, fw, fh);
        gl.use_program(Some(res.comp_program));
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(res.tex_b));
        gl.uniform_1_i32(res.comp_tex_loc.as_ref(), 0);
        gl.uniform_2_f32(res.comp_res_loc.as_ref(), fw as f32, fh as f32);
        gl.uniform_1_f32(res.comp_radius_loc.as_ref(), radius_px);
        if is_light {
            gl.uniform_3_f32(res.comp_tint_loc.as_ref(), 0.91, 0.92, 0.94);
            gl.uniform_1_f32(res.comp_tint_strength_loc.as_ref(), 0.65);
            gl.uniform_1_f32(res.comp_light_loc.as_ref(), 1.0);
        } else {
            gl.uniform_3_f32(res.comp_tint_loc.as_ref(), 0.067, 0.075, 0.094);
            gl.uniform_1_f32(res.comp_tint_strength_loc.as_ref(), 0.56);
            gl.uniform_1_f32(res.comp_light_loc.as_ref(), 0.0);
        }
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
    }
}
