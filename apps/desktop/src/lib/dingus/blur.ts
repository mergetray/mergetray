/**
 * Motion blur by averaging: the same scene drawn at several moments within one
 * frame. Works on finished pixels, so a blurred frame matches a sharp one.
 */
import {
  AddEquation,
  CustomBlending,
  FramebufferTexture,
  HalfFloatType,
  Mesh,
  OneFactor,
  OneMinusSrcAlphaFactor,
  OrthographicCamera,
  PlaneGeometry,
  Scene,
  ShaderMaterial,
  Vector2,
  WebGLRenderTarget,
  type Texture,
  type WebGLRenderer,
} from "three";

const vertexShader = /* glsl */ `
  varying vec2 at;
  void main() {
    at = uv;
    gl_Position = vec4(position.xy, 0.0, 1.0);
  }
`;

const fragmentShader = /* glsl */ `
  varying vec2 at;
  uniform sampler2D picture;
  uniform float weight;
  void main() {
    gl_FragColor = texture2D(picture, at) * weight;
  }
`;

export function createBlur() {
  const camera = new OrthographicCamera();
  const geometry = new PlaneGeometry(2, 2);
  /** Draws a picture over everything already there: adding to it, or covering it. */
  const stamp = (adding: boolean) => {
    const scene = new Scene();
    const material = new ShaderMaterial({
      vertexShader,
      fragmentShader,
      uniforms: { picture: { value: null }, weight: { value: 1 } },
      depthTest: false,
      depthWrite: false,
      transparent: true,
      blending: CustomBlending,
      blendEquation: AddEquation,
      blendSrc: OneFactor,
      blendDst: adding ? OneFactor : OneMinusSrcAlphaFactor,
    });
    const mesh = new Mesh(geometry, material);
    mesh.frustumCulled = false;
    scene.add(mesh);
    return {
      draw(renderer: WebGLRenderer, picture: Texture, weight: number) {
        const { uniforms } = material;
        if (uniforms["picture"]) uniforms["picture"].value = picture;
        if (uniforms["weight"]) uniforms["weight"].value = weight;
        renderer.render(scene, camera);
      },
      prepare: (renderer: WebGLRenderer) => renderer.compileAsync(scene, camera),
      dispose() {
        material.dispose();
      },
    };
  };
  const add = stamp(true);
  const cover = stamp(false);
  const size = new Vector2();
  let moment: FramebufferTexture | null = null;
  let sum: WebGLRenderTarget | null = null;

  const release = () => {
    moment?.dispose();
    sum?.dispose();
  };

  return {
    prepare: (renderer: WebGLRenderer) =>
      Promise.all([add.prepare(renderer), cover.prepare(renderer)]),
    /**
     * Averages `count` moments, each drawn to the cleared canvas by `drawMoment`.
     * Uses the canvas as scratch, and returns a function that lays the result over it.
     */
    average(renderer: WebGLRenderer, count: number, drawMoment: (index: number) => void) {
      renderer.getDrawingBufferSize(size);
      if (!moment || sum?.width !== size.x || sum.height !== size.y) {
        release();
        moment = new FramebufferTexture(size.x, size.y);
        sum = new WebGLRenderTarget(size.x, size.y, { type: HalfFloatType, depthBuffer: false });
      }
      const [frame, total] = [moment, sum];
      renderer.setRenderTarget(total);
      renderer.clear();
      for (let index = 0; index < count; index += 1) {
        renderer.setRenderTarget(null);
        renderer.clear();
        drawMoment(index);
        renderer.copyFramebufferToTexture(frame);
        renderer.setRenderTarget(total);
        add.draw(renderer, frame, 1 / count);
      }
      renderer.setRenderTarget(null);
      return () => {
        cover.draw(renderer, total.texture, 1);
      };
    },
    dispose() {
      release();
      add.dispose();
      cover.dispose();
      geometry.dispose();
    },
  };
}
