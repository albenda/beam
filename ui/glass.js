// Beam's glass. Every panel, button and disc in the window is a piece of glass over a quiet ground:
// it bends what lies behind it at its edge, splits the colors a little, and catches light on its rim.
// CSS can blur what is behind an element but not bend it, and WebKit has no filter that could, so
// the ground and the glass are drawn here with WebGL and the words and pictures stay ordinary HTML.
//
// The page marks its pieces with data-glass="disc|pill|bar|primary|card" (on the ground) or
// "sheet|drawer|menu|toast" (above everything). BeamGlass.sync() reads where they are; they flow
// there on springs. Nothing is drawn while nothing moves. Without WebGL the page falls back to CSS.
window.BeamGlass = (() => {
  const root = document.documentElement;
  const calm = window.matchMedia('(prefers-reduced-motion: reduce)');
  const now = () => performance.now();
  const clamp = (v, a, b) => Math.max(a, Math.min(b, v));

  const VERT = `#version 300 es
    in vec2 a; uniform vec4 uQuad; uniform vec2 uView; out vec2 p;
    void main(){ p = mix(uQuad.xy, uQuad.zw, a); gl_Position = vec4(p/uView*vec2(2.,-2.)+vec2(-1.,1.), 0., 1.); }`;

  // The ground: near black or near white, thin arcs around this computer, and its light.
  const GROUND = `
    float gArc = 1.;
    uniform vec2 uO, uView; uniform vec4 uLight; uniform vec4 uQuiet; uniform vec3 uPulse; uniform vec4 uSpark;
    uniform float uDark, uHaze, uStep;
    float hash(vec2 q){ q = fract(q*vec2(123.34, 345.45)); q += dot(q, q+34.345); return fract(q.x*q.y); }
    float noise(vec2 q){ vec2 i = floor(q), f = fract(q); f = f*f*(3.-2.*f);
      return mix(mix(hash(i), hash(i+vec2(1,0)), f.x), mix(hash(i+vec2(0,1)), hash(i+vec2(1,1)), f.x), f.y); }
    float mist(vec2 q){ return noise(q)*.6+noise(q*2.1+7.)*.28+noise(q*4.3+3.)*.12; }
    float ringAt(float r, float R, float s){ float d = (r-R)/s; return exp(-d*d); }
    vec3 ground(vec2 q, float soft){
      vec2 v = q-uO; float r = length(v)+1e-3, a = atan(v.x, -v.y);
      float da = a-uLight.x; da = abs(mod(da+3.14159, 6.28318)-3.14159);
      float open = uLight.y*(1.+70./(r+60.));
      float cone = exp(-pow(da/open, 2.))*.72+exp(-pow(da/open*2.4, 2.))*.28;
      float beam = cone*exp(-r/uLight.w*.8)*smoothstep(18., 150., r)*uLight.z;
      beam *= 1.-smoothstep(uLight.w*.55, uLight.w*1.35, r);
      beam *= .86+.28*mist(q/260.+vec2(uHaze, -uHaze*.6));
      float halo = exp(-r/150.)*(.5+.5*uLight.z);
      float s = .62+soft*7., arc = 0.;
      arc += ringAt(r, uStep*.30, s)+ringAt(r, uStep*.585, s)+ringAt(r, uStep, s)+ringAt(r, uStep*1.46, s)+ringAt(r, uStep*1.97, s)+ringAt(r, uStep*2.55, s)+ringAt(r, uStep*3.2, s);
      arc *= .62/s*1.35+soft*.05;
      arc *= gArc;
      float wave = exp(-pow((r-uPulse.x)/(46.+soft*20.), 2.))*uPulse.y;
      vec2 b = abs(q-uQuiet.xy)-uQuiet.zw; float quiet = smoothstep(0., 34., length(max(b, 0.)));
      arc *= mix(1., quiet, step(1., uQuiet.z));
      vec2 sp = q-uSpark.xy; float spark = exp(-dot(sp, sp)/(uSpark.z*uSpark.z*(1.+soft)))*uSpark.w;
      float up = q.y/uView.y;
      vec3 dark = mix(vec3(.094,.096,.106), vec3(.062,.063,.071), up);
      dark += beam*vec3(.050,.145,.470)+beam*beam*vec3(.05,.13,.20)+halo*vec3(.018,.050,.150);
      dark += arc*(vec3(.070,.073,.084)+beam*vec3(.28,.48,.95)+wave*vec3(.22,.42,.95))+wave*vec3(.006,.018,.055);
      dark += spark*vec3(.20,.46,1.0);
      vec3 light = mix(vec3(.985,.987,.992), vec3(.942,.947,.958), up);
      light -= beam*vec3(.300,.170,.012)+halo*vec3(.060,.034,.002);
      light -= arc*(vec3(.088,.086,.078)+beam*vec3(.34,.20,.0)+wave*vec3(.42,.24,.0))+wave*vec3(.030,.016,.0);
      light -= spark*vec3(.62,.36,.02);
      return mix(light, dark, uDark);
    }`;

  const GLASS = `
    uniform vec4 uBox[3]; uniform float uRound[3]; uniform int uCount; uniform float uMelt, uCorner;
    uniform vec4 uForm;   // width of the bent edge, how far it bends, magnification, frost
    uniform vec4 uTint;   // color and how much of it
    uniform vec4 uShade;  // shadow: down, blur, strength; brightness of the rim
    uniform vec2 uSun; uniform float uShow, uGlow, uPx, uLamp; uniform vec2 uClip;
    float box(vec2 q, vec4 b, float r){
      vec2 d = abs(q-b.xy)-b.zw+r; vec2 m = max(d, 0.);
      return min(max(d.x, d.y), 0.)+pow(pow(m.x, uCorner)+pow(m.y, uCorner)+1e-6, 1./uCorner)-r; }
    float melt(float a, float b, float k){ float h = max(k-abs(a-b), 0.)/k; return min(a, b)-h*h*h*k/6.; }
    float shape(vec2 q){
      float d = box(q, uBox[0], uRound[0]);
      if (uCount > 1) d = melt(d, box(q, uBox[1], uRound[1]), uMelt);
      if (uCount > 2) d = melt(d, box(q, uBox[2], uRound[2]), uMelt);
      return d; }
    vec3 behind(vec2 q, float soft);
    void main(){
      float d = shape(p), aa = .8*uPx;
      float cover = smoothstep(aa, -aa, d);
      float s = shape(p-vec2(0., uShade.x));
      float shadow = uShade.z*pow(1.-smoothstep(-uShade.y*.7, uShade.y, s), 1.8);
      shadow = max(shadow, mix(.15, .55, uDark)*exp(-max(d, 0.)*max(d, 0.)/5.)); // where it touches
      vec3 col = vec3(0.);
      if (cover > 0.) {
        vec2 e = vec2(.6, 0.);
        vec2 g = vec2(shape(p+e.xy)-shape(p-e.xy), shape(p+e.yx)-shape(p-e.yx)); g /= max(length(g), 1e-4);
        float t = clamp(-d/uForm.x, 0., 1.), k = 1.-t;
        float slope = min(k/sqrt(max(1.-k*k, .03)), 4.2);
        vec3 n = normalize(vec3(g*slope*.86, 1.));
        vec3 way = refract(vec3(0., 0., -1.), n, .66);
        vec2 bend = way.xy/max(-way.z, .22)*uForm.y-(p-uBox[0].xy)*uForm.z*smoothstep(0., .6, t);
        // An arc that runs along the edge would fold into a loop there: it fades out instead.
        FADE_ARCS
        float frost = uForm.w*mix(.35, 1., smoothstep(.0, .75, t));
        col = vec3(behind(p+bend*(1.-.035*k), frost).r, behind(p+bend, frost).g, behind(p+bend*(1.+.035*k), frost).b);
        float side = dot(g, uSun);
        float high = clamp((uBox[0].y+uBox[0].w-p.y)/(2.*uBox[0].w), 0., 1.);
        // The body of the glass: its own color, a sheen from above, the light it gathers below.
        col = mix(col, uTint.rgb*(uGlow > 0. ? .90+.22*high : 1.), uTint.a);
        // The device inside lights the glass around it with its own screen.
        vec2 l = (p-uBox[0].xy)/uBox[0].zw+vec2(0., .12);
        col += uLamp*exp(-dot(l, l)*2.6)*mix(vec3(-.075,-.040,.0), vec3(.030,.085,.215), uDark);
        float lit = mix(.5, 1., uDark);
        col += pow(high, 1.6)*.045*lit*uShade.w;
        float edge = pow(k, 2.4);
        col += edge*max(-side, 0.)*mix(vec3(.0), vec3(.10,.14,.22), uDark)*uShade.w;
        col -= edge*mix(vec3(.24,.215,.175), vec3(.0), uDark)*(1.-uGlow*.6)*(.35+.65*max(side, 0.));
        // The rim: one bright line that follows the light, a weaker one across from it.
        float line = exp(-pow((d+1.15*uPx+.25)/(.62*uPx+.25), 2.));
        float spec = pow(max(side, 0.), 2.2)+.62*pow(max(-side, 0.), 3.2);
        float rim = (spec*(line*.80+edge*.20)+line*.13)*uShade.w;
        // On colored glass the light keeps the color of the glass.
        col = uGlow > 0. ? mix(col, vec3(.80,.89,1.), min(rim*.95, 1.)) : col+rim*mix(vec3(1.0), vec3(.92,.96,1.), uDark);
        float glint = exp(-pow((t-.20)/.10, 2.))*pow(max(side, 0.), 9.);
        col += glint*.20*uShade.w;
        col = mix(col, vec3(.30,.60,1.), edge*uGlow*.30);
      }
      float a = cover+(1.-cover)*shadow;
      col = clamp(col, 0., 1.)*cover;
      col += (hash(p*7.31+.5)-.5)/255.*cover;
      // What scrolls out of its area fades with the words beside it.
      float inside = smoothstep(uClip.x, uClip.x+20., p.y)*smoothstep(uClip.y, uClip.y-20., p.y);
      out_ = vec4(col, a)*uShow*inside; }`;

  const HEAD = `#version 300 es
    precision highp float; in vec2 p; out vec4 out_;`;
  const FRAG_GROUND = `${HEAD}${GROUND} void main(){ out_ = vec4(ground(p, 0.)+(hash(p*7.31)-.5)/255., 1.); }`;
  const FRAG_GLASS = `${HEAD}${GROUND}${GLASS.replace('FADE_ARCS', 'gArc = 1.-smoothstep(.55, .85, abs(dot(g, normalize(p-uO))))*smoothstep(.0, .25, k)*uLamp;')} vec3 behind(vec2 q, float soft){ return ground(q, soft); }`;
  // Above everything, what is behind is a picture of the window itself.
  const FRAG_OVER = `${HEAD} uniform float uDark; uniform vec2 uView; uniform sampler2D uSharp, uSoft; uniform float uDim;
    float hash(vec2 q){ q = fract(q*vec2(123.34, 345.45)); q += dot(q, q+34.345); return fract(q.x*q.y); }${GLASS.replace('FADE_ARCS', '')}
    vec3 behind(vec2 q, float soft){ vec2 u = clamp(q/uView, .002, .998);
      return mix(texture(uSharp, u).rgb, texture(uSoft, u).rgb, smoothstep(0., .55, soft))*(1.-uDim); }`;
  const FRAG_VEIL = `${HEAD} uniform vec4 uColor; void main(){ out_ = vec4(uColor.rgb*uColor.a, uColor.a); }`;
  const FRAG_BLUR = `${HEAD} uniform sampler2D uSharp; uniform vec2 uView, uStep;
    void main(){ vec2 u = p/uView; vec3 c = vec3(0.); float w = 0.;
      for (int i = -8; i <= 8; i++) { float g = exp(-float(i*i)/26.); c += texture(uSharp, clamp(u+uStep*float(i), .001, .999)).rgb*g; w += g; }
      out_ = vec4(c/w, 1.); }`;

  class Painter {
    constructor(canvas, frags) {
      this.canvas = canvas;
      const gl = this.gl = canvas.getContext('webgl2', { alpha: true, premultipliedAlpha: true, antialias: false, preserveDrawingBuffer: true, powerPreference: 'low-power' });
      if (!gl) throw new Error('no WebGL');
      const corner = gl.createBuffer();
      gl.bindBuffer(gl.ARRAY_BUFFER, corner);
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), gl.STATIC_DRAW);
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
      this.programs = Object.fromEntries(Object.entries(frags).map(([name, frag]) => [name, this.build(frag)]));
    }
    build(frag) {
      const { gl } = this;
      const program = gl.createProgram();
      for (const [type, code] of [[gl.VERTEX_SHADER, VERT], [gl.FRAGMENT_SHADER, frag]]) {
        const shader = gl.createShader(type);
        gl.shaderSource(shader, code);
        gl.compileShader(shader);
        if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader));
        gl.attachShader(program, shader);
      }
      gl.bindAttribLocation(program, 0, 'a');
      gl.linkProgram(program);
      if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
      const at = {};
      for (let i = gl.getProgramParameter(program, gl.ACTIVE_UNIFORMS) - 1; i >= 0; i--) {
        const { name, type, size } = gl.getActiveUniform(program, i);
        at[name.replace('[0]', '')] = { where: gl.getUniformLocation(program, name), type, size };
      }
      return { program, at };
    }
    draw(name, values, quad) {
      const { gl } = this;
      const { program, at } = this.programs[name];
      gl.useProgram(program);
      for (const [key, v] of Object.entries({ ...values, uQuad: quad })) {
        const u = at[key];
        if (!u || v === undefined) continue;
        if (u.type === gl.FLOAT) u.size > 1 ? gl.uniform1fv(u.where, v) : gl.uniform1f(u.where, v);
        else if (u.type === gl.FLOAT_VEC2) gl.uniform2fv(u.where, v);
        else if (u.type === gl.FLOAT_VEC3) gl.uniform3fv(u.where, v);
        else if (u.type === gl.FLOAT_VEC4) gl.uniform4fv(u.where, v);
        else gl.uniform1i(u.where, v);
      }
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    }
    size(w, h, scale) {
      const W = Math.round(w * scale), H = Math.round(h * scale);
      if (this.canvas.width !== W || this.canvas.height !== H) { this.canvas.width = W; this.canvas.height = H; }
      this.gl.viewport(0, 0, W, H);
    }
  }

  // ---------- What each kind of glass is like
  function look(kind, w, h, dark) {
    const low = Math.min(w, h);
    const white = [1, 1, 1], ink = [0.13, 0.135, 0.155];
    const base = dark
      ? { tint: [0.60, 0.68, 0.86, 0.085], shade: [10, 30, 0.42, 1], glow: 0, corner: 2 }
      : { tint: [...white, 0.44], shade: [9, 26, 0.13, 1], glow: 0, corner: 2 };
    switch (kind) {
      case 'disc': return { ...base, form: [low * 0.32, low * 0.28, 0.10, 0] };
      case 'pill': return { ...base, form: [low * 0.48, low * 0.42, 0, 0.12], shade: dark ? [5, 18, 0.34, 0.9] : [5, 16, 0.11, 1] };
      case 'primary': return { ...base, tint: dark ? [0.165, 0.455, 0.965, 0.90] : [0.095, 0.40, 0.925, 0.93], glow: 1, form: [low * 0.48, low * 0.42, 0, 0.12], shade: dark ? [6, 22, 0.40, 0.95] : [6, 20, 0.22, 0.8] };
      case 'card': return { ...base, corner: 2.5, form: [20, 24, 0, 0.5], tint: dark ? [...ink, 0.34] : [...white, 0.62], shade: dark ? [16, 46, 0.55, 1] : [16, 46, 0.20, 1] };
      case 'toast': return { ...base, form: [low * 0.48, 16, 0, 0.9], tint: dark ? [...ink, 0.40] : [...white, 0.66], shade: dark ? [10, 34, 0.55, 1] : [10, 32, 0.20, 1] };
      case 'menu': return { ...base, corner: 2.5, form: [18, 22, 0, 1], tint: dark ? [...ink, 0.46] : [...white, 0.68], shade: dark ? [16, 50, 0.6, 1] : [16, 46, 0.22, 1] };
      default: return { ...base, corner: 2.6, form: [26, 34, 0, 1], tint: dark ? [...ink, 0.50] : [...white, 0.70], shade: dark ? [24, 80, 0.62, 1] : [24, 74, 0.26, 1] };
    }
  }
  const OVER = ['sheet', 'drawer', 'menu', 'toast'];
  const VEIL = ['sheet', 'drawer'];

  let lower, upper, over, soft;      // the two canvases' painters, the window's picture, its blur
  let on = false, running = false, wake = 0, last = 0;
  let quality = 1, slow = 0, timed = 0;
  let calmly = false, drawn = 0;     // only the ring of light is moving; when the last frame was drawn
  const pieces = new Map();          // key -> piece of glass
  const scene = {
    dark: 1, origin: [470, 520], quiet: [0, 0, 0, 0], sun: [-0.56, -0.83], sunTo: [-0.56, -0.83],
    step: { p: 300, v: 0 }, stepTo: 300, light: [0, 0.42, 0.34, 420], lightTo: [0, 0.42, 0.34, 420], pulse: 0, pulseAt: 0, searching: false, off: false,
    veil: 0, flight: null, haze: 0,
  };
  let source = null, sourceAt = 0;   // the last thing that was pressed: a sheet grows out of it
  let pictureOld = true;

  const spring = (s, to, dt, stiff, damp) => {
    s.v += ((to - s.p) * stiff - s.v * damp) * dt;
    s.p += s.v * dt;
    if (Math.abs(to - s.p) < 0.02 && Math.abs(s.v) < 0.4) { s.p = to; s.v = 0; return false; }
    return true;
  };
  const still = (r) => ['x', 'y', 'w', 'h', 'r'].reduce((o, k) => { o[k] = { p: r[k], v: 0 }; return o; }, {});

  function rectOf(el) {
    // Where the element stands without what is animating around it.
    const b = el.getBoundingClientRect();
    const corner = getComputedStyle(el).borderTopLeftRadius;
    const own = corner.includes('%') ? 1e4 : parseFloat(corner) || 0;
    return { x: b.left + b.width / 2, y: b.top + b.height / 2, w: b.width / 2, h: b.height / 2, r: Math.min(own, b.width / 2, b.height / 2) };
  }

  /** Reads the page again. Call it after anything in the window has changed. */
  function sync() {
    if (!on) return;
    const seen = new Set();
    document.querySelectorAll('[data-glass]').forEach((el) => {
      const kind = el.dataset.glass;
      const key = el.dataset.piece || el.id || kind;
      const to = rectOf(el);
      if (!to.w || !to.h) return;
      seen.add(key);
      let piece = pieces.get(key);
      if (!piece || piece.leaving) {
        const back = piece;
        piece = { key, kind, el, swell: { p: 1, v: 0 }, press: 1, show: { p: 0, v: 0 }, born: now() };
        let from = back && { x: back.x.p, y: back.y.p, w: back.w.p, h: back.h.p, r: back.r.p };
        if (!from) {
          const grows = VEIL.concat('menu').includes(kind) && source && now() - sourceAt < 900 && source;
          from = grows || { ...to, w: to.w * 0.86, h: to.h * 0.86, r: to.r * 0.86, y: to.y + (kind === 'toast' ? 26 : kind === 'card' ? 18 : 0) };
          if (kind === 'drawer') from = { ...to, x: to.x + (to.x > innerWidth / 2 ? 1 : -1) * to.w * 0.6, w: to.w * 0.5 };
          piece.from = grows || null;
        }
        Object.assign(piece, still(calm.matches ? to : from));
        if (back) piece.show.p = back.show.p;
        pieces.set(key, piece);
      }
      piece.el = el;
      piece.kind = kind;
      piece.to = to;
      const area = el.closest('.scrolls')?.getBoundingClientRect();
      piece.clip = area ? [area.top, area.bottom] : null;
      piece.leaving = false;
    });
    for (const [key, piece] of pieces) {
      if (seen.has(key) || piece.leaving) continue;
      piece.leaving = true;
      piece.el = null;
      if (piece.from && !calm.matches) piece.to = piece.from;
      else piece.to = { ...piece.to, w: piece.to.w * 0.9, h: piece.to.h * 0.9 };
    }
    const self = document.querySelector('[data-origin]');
    if (self) { const r = rectOf(self); scene.origin = [r.x, r.y]; }
    // One arc runs through the devices, the others keep their distance from their names.
    const discs = [...pieces.values()].filter(s => s.kind === 'disc' && s.key !== 'selfOrb' && !s.leaving);
    scene.stepTo = discs.length && discs.length < 6
      ? Math.min(...discs.map(s => Math.hypot(s.to.x - scene.origin[0], s.to.y - scene.origin[1]))) + 4 : innerHeight * 0.5;
    const words = document.querySelector('.empty[data-quiet]') || document.querySelector('[data-quiet]');
    const r = words?.textContent && words.getBoundingClientRect();
    scene.quiet = r && r.width ? [r.left + r.width / 2, r.top + r.height / 2, r.width / 2 + 4, r.height / 2 + 2] : [0, 0, 0, 0];
    pictureOld = true;
    run();
  }

  /** What is going on: { dark, searching, off, target, flying: 'out'|'in'|null, asking } */
  function tell(news) {
    if (!on) return;
    scene.dark = news.dark ? 1 : 0;
    scene.searching = news.searching;
    scene.off = news.off;
    scene.target = news.target || null;
    scene.asking = news.asking;
    if (news.flying && !calm.matches) {
      if (!scene.flight || scene.flight.way !== news.flying || scene.flight.target !== news.target) scene.flight = { way: news.flying, target: news.target, start: now() };
      scene.flight.stop = false;
    } else if (scene.flight) scene.flight.stop = true;
    aim();
    run();
  }

  function aim() {
    const goal = scene.target && pieces.get(scene.target);
    if (goal && !goal.leaving) {
      const dx = goal.to.x - scene.origin[0], dy = goal.to.y - scene.origin[1];
      const far = Math.hypot(dx, dy);
      scene.lightTo = [Math.atan2(dx, -dy), clamp(goal.to.w / far * 0.95, 0.12, 0.36), scene.flight || scene.asking ? 1.0 : 0.72, far * 1.12 + 40];
    } else if (scene.off) scene.lightTo = [0, 0.5, 0.05, 300];
    else scene.lightTo = [0, 0.46, scene.searching ? 0.5 : 0.40, clamp(innerHeight * 0.95, 400, 1000)];
  }

  // ---------- One frame
  function step(t) {
    const dt = Math.min(0.032, (t - last) / 1000 || 0.016);
    last = t;
    let moving = false;
    const quick = calm.matches;
    for (const [key, s] of pieces) {
      const over = OVER.includes(s.kind);
      const stiff = over ? 210 : 260, damp = over ? 21 : 20;
      for (const k of ['x', 'y', 'w', 'h', 'r']) {
        if (quick) { s[k].p = s.to[k]; s[k].v = 0; }
        // Width runs a little ahead of height, so a panel pours out instead of zooming.
        else moving = spring(s[k], s.to[k], dt, k === 'w' ? stiff * 1.18 : stiff, damp) || moving;
      }
      moving = spring(s.swell, s.press, dt, 420, 17) || moving;
      const show = s.leaving ? 0 : 1, rate = s.leaving ? (s.from ? 7 : 12) : 13;
      if (Math.abs(show - s.show.p) > 0.004) { s.show.p += (show - s.show.p) * Math.min(1, dt * rate); moving = true; } else s.show.p = show;
      if (s.leaving && s.show.p < 0.02) { pieces.delete(key); moving = true; }
    }
    const veil = [...pieces.values()].some(s => VEIL.includes(s.kind) && !s.leaving) ? 1 : 0;
    if (Math.abs(veil - scene.veil) > 0.004) { scene.veil += (veil - scene.veil) * Math.min(1, dt * (quick ? 60 : 9)); moving = true; } else scene.veil = veil;
    for (let i = 0; i < 4; i++) {
      const far = scene.lightTo[i] - scene.light[i];
      if (Math.abs(far) > (i === 3 ? 0.6 : 0.0015)) { scene.light[i] += far * Math.min(1, dt * (quick ? 60 : 5.5)); moving = true; } else scene.light[i] = scene.lightTo[i];
    }
    for (let i = 0; i < 2; i++) {
      const far = scene.sunTo[i] - scene.sun[i];
      if (Math.abs(far) > 0.003) { scene.sun[i] += far * Math.min(1, dt * 7); moving = true; }
    }
    if (quick) scene.step = { p: scene.stepTo, v: 0 };
    else moving = spring(scene.step, scene.stepTo, dt, 60, 13) || moving;
    // A ring of light goes out over the arcs: often while looking for devices, else now and then.
    scene.pulse = 0;
    calmly = !moving && !scene.flight;
    if (!quick && !scene.off && quality > 0.4 && !scene.veil && !scene.flight) {
      const every = scene.searching ? 4200 : 24000, takes = 3200;
      const since = t - scene.pulseAt;
      if (since > every) scene.pulseAt = t;
      if (t - scene.pulseAt < takes) { scene.pulse = (t - scene.pulseAt) / takes; moving = true; }
      else { clearTimeout(wake); wake = setTimeout(run, every - (t - scene.pulseAt) + 20); }
    }
    if (scene.flight) moving = true;
    if (moving && scene.light[2] > 0.3) scene.haze += dt * 0.05;
    return moving;
  }

  const flightTime = 1250;
  function drops() {
    const f = scene.flight;
    if (!f) return null;
    const a = pieces.get('selfOrb'), b = pieces.get(f.target);
    if (!a || !b || b.leaving) { scene.flight = null; return null; }
    const gone = now() - f.start;
    if (f.stop && Math.floor(gone / flightTime) > Math.floor((f.seen || 0) / flightTime)) { scene.flight = null; b.swell.v = 1.6; return null; }
    if (Math.floor(gone / flightTime) > Math.floor((f.seen || 0) / flightTime)) (f.way === 'out' ? b : a).swell.v = 1.1;
    f.seen = gone;
    let u = (gone % flightTime) / flightTime;
    if (f.way === 'in') u = 1 - u;
    const e = u < 0.5 ? 2 * u * u : 1 - 2 * (1 - u) ** 2;
    const [x, y] = [a.x.p + (b.x.p - a.x.p) * e, a.y.p + (b.y.p - a.y.p) * e];
    const size = 11 + 5 * Math.sin(Math.PI * u);
    return { a, b, x, y, size, bright: Math.sin(Math.PI * clamp(u, 0, 1)) };
  }

  const boxOf = (s) => [s.x.p, s.y.p, Math.max(1, s.w.p * s.swell.p), Math.max(1, s.h.p * s.swell.p)];

  function glass(painter, name, common, s, dark, extra) {
    const b = boxOf(s);
    const l = look(s.kind, s.to.w * 2, s.to.h * 2, dark);
    const boxes = extra ? [...b, extra.x, extra.y, extra.size, extra.size, ...boxOf(extra.other)] : [...b, 0, 0, 1, 1, 0, 0, 1, 1];
    const round = (piece, box) => clamp(piece.r.p * piece.swell.p, 1, Math.min(box[2], box[3]));
    const reach = l.shade[0] + l.shade[1] + 4;
    let quad = [b[0] - b[2] - reach, b[1] - b[3] - reach, b[0] + b[2] + reach, b[1] + b[3] + reach];
    if (extra) {
      const o = boxOf(extra.other);
      quad = [Math.min(quad[0], o[0] - o[2] - reach), Math.min(quad[1], o[1] - o[3] - reach), Math.max(quad[2], o[0] + o[2] + reach), Math.max(quad[3], o[1] + o[3] + reach)];
    }
    painter.draw(name, {
      ...common, uBox: boxes, uCount: extra ? 3 : 1, uMelt: 46, uCorner: l.corner,
      uRound: [round(s, b), extra ? extra.size : 1, extra ? round(extra.other, boxOf(extra.other)) : 1],
      uForm: l.form, uTint: l.tint, uShade: l.shade, uGlow: l.glow, uShow: s.show.p, uSun: scene.sun, uLamp: s.kind === 'disc' ? 1 : 0, uClip: s.clip || [-1e4, 1e4],
    }, quad);
  }

  function paintGround(scale) {
    const w = innerWidth, h = innerHeight, { gl } = lower;
    lower.size(w, h, scale);
    const drop = drops();
    const wave = scene.pulse;
    const common = {
      uView: [w, h], uDark: scene.dark, uO: scene.origin, uLight: scene.light, uQuiet: scene.quiet, uStep: scene.step.p, uHaze: scene.haze,
      uPulse: [70 + wave * 1050, wave ? Math.sin(Math.PI * Math.min(1, wave * 1.15)) ** 1.4 * (scene.searching ? 0.9 : 0.55) : 0, 0],
      uSpark: drop ? [drop.x, drop.y, 34, drop.bright * 0.55] : [0, 0, 1, 0], uPx: 1 / scale,
    };
    gl.disable(gl.BLEND);
    lower.draw('ground', common, [0, 0, w, h]);
    gl.enable(gl.BLEND);
    for (const s of pieces.values()) {
      if (OVER.includes(s.kind) || (drop && (s === drop.a || s === drop.b))) continue;
      if (s.kind !== 'card') glass(lower, 'glass', common, s, scene.dark);
    }
    if (drop) glass(lower, 'glass', common, drop.a, scene.dark, { ...drop, other: drop.b });
    for (const s of pieces.values()) if (s.kind === 'card') glass(lower, 'glass', common, s, scene.dark);
  }

  // The window's picture, for the glass above it: the ground as drawn, then the words and pictures.
  const sheet2d = document.createElement('canvas');
  function takePicture(scale) {
    const w = innerWidth, h = innerHeight, { gl } = upper;
    const c = sheet2d.getContext('2d');
    sheet2d.width = Math.round(w * scale); sheet2d.height = Math.round(h * scale);
    c.drawImage(lower.canvas, 0, 0, sheet2d.width, sheet2d.height);
    c.setTransform(scale, 0, 0, scale, 0, 0);
    const app = document.getElementById('app');
    app.querySelectorAll('img').forEach((img) => {
      const b = img.getBoundingClientRect();
      if (b.width && img.complete && img.naturalWidth) c.drawImage(img, b.left, b.top, b.width, b.height);
    });
    const walk = document.createTreeWalker(app, NodeFilter.SHOW_TEXT);
    const range = document.createRange();
    c.textBaseline = 'middle';
    c.textAlign = 'center';
    while (walk.nextNode()) {
      const node = walk.currentNode, words = node.data.trim();
      if (!words) continue;
      const own = getComputedStyle(node.parentElement);
      if (own.visibility === 'hidden') continue;
      range.selectNodeContents(node);
      const b = range.getBoundingClientRect(), home = node.parentElement.getBoundingClientRect();
      if (!b.width) continue;
      c.save();
      c.beginPath(); c.rect(home.left, home.top - 4, home.width, home.height + 8); c.clip();
      c.font = `${own.fontWeight} ${own.fontSize} ${own.fontFamily}`;
      c.fillStyle = own.color;
      c.direction = own.direction;
      c.fillText(words, b.left + b.width / 2, b.top + b.height / 2, b.width);
      c.restore();
    }
    c.setTransform(1, 0, 0, 1, 0, 0);
    const keep = (tex) => { for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, k, v); return tex; };
    over = over || gl.createTexture();
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, over);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, sheet2d);
    keep(over);
    // Blurred at a fifth of the size, sideways and down, twice.
    const bw = Math.max(8, Math.round(w / 5)), bh = Math.max(8, Math.round(h / 5));
    soft = soft || [0, 1].map(() => ({ tex: gl.createTexture(), frame: gl.createFramebuffer() }));
    for (const s of soft) {
      if (s.w !== bw || s.h !== bh) {
        gl.bindTexture(gl.TEXTURE_2D, s.tex);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, bw, bh, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
        keep(s.tex);
        gl.bindFramebuffer(gl.FRAMEBUFFER, s.frame);
        gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, s.tex, 0);
        s.w = bw; s.h = bh;
      }
    }
    gl.disable(gl.BLEND);
    gl.viewport(0, 0, bw, bh);
    const pass = (from, to, dx, dy, flip) => {
      gl.bindFramebuffer(gl.FRAMEBUFFER, to.frame);
      gl.bindTexture(gl.TEXTURE_2D, from);
      upper.draw('blur', { uView: [w, h], uSharp: 0, uStep: [dx / bw, dy / bh] }, flip ? [0, h, w, 0] : [0, 0, w, h]);
    };
    // A framebuffer has its first row below, so each pass turns the picture over once.
    pass(over, soft[0], 1, 0, true);
    pass(soft[0].tex, soft[1], 0, 1, true);
    pass(soft[1].tex, soft[0], 1.7, 0, true);
    pass(soft[0].tex, soft[1], 0, 1.7, true);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.enable(gl.BLEND);
    pictureOld = false;
  }

  function paintOver(scale) {
    const list = [...pieces.values()].filter(s => OVER.includes(s.kind));
    const shown = list.length > 0 || scene.veil > 0.004;
    const display = shown ? '' : 'none';
    if (upper.canvas.style.display !== display) upper.canvas.style.display = display;
    if (!shown) return;
    const w = innerWidth, h = innerHeight, { gl } = upper;
    if (pictureOld || scene.flight) takePicture(scale);
    upper.size(w, h, scale);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT);
    const dim = scene.dark ? 0.46 : 0.20;
    if (scene.veil > 0.004) upper.draw('veil', { uView: [w, h], uColor: [scene.dark ? 0.01 : 0.10, scene.dark ? 0.012 : 0.12, scene.dark ? 0.02 : 0.17, scene.veil * dim] }, [0, 0, w, h]);
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, soft[1].tex);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, over);
    for (const s of list) glass(upper, 'over', { uView: [w, h], uDark: scene.dark, uSharp: 0, uSoft: 1, uDim: VEIL.includes(s.kind) ? scene.veil * dim * 0.5 : 0, uPx: 1 / scale }, s, scene.dark);
  }

  function frame(t) {
    running = false;
    if (!on || document.hidden) return;
    if (calmly && t - drawn < 30) { run(); return; }   // half the frames are enough for a slow ring
    const gap = t - last;
    const moving = step(t);
    drawn = t;
    // Whatever it took to keep the motion smooth, what stays on the screen is drawn in full.
    const scale = Math.min(devicePixelRatio || 1, 2) * (moving ? quality : 1);
    const began = now();
    paintGround(scale);
    paintOver(scale);
    // The first frames also prepare the programs, so a later one is measured.
    if (pieces.size > 3 && timed < 6 && ++timed === 6) {
      // One frame on the clock shows whether there is a graphics card behind this.
      lower.gl.readPixels(0, 0, 1, 1, lower.gl.RGBA, lower.gl.UNSIGNED_BYTE, new Uint8Array(4));
      const took = now() - began;
      if (took > 9) quality = took > 24 ? 0.4 : 0.7;
    }
    // A computer that cannot keep up gets a coarser picture, and then a calmer one.
    if (moving && gap < 400) {
      slow = slow * 0.92 + (gap > 42 ? 1 : 0) * 0.08;
      if (slow > 0.7 && quality > 0.4) { quality = quality > 0.7 ? 0.7 : 0.4; slow = 0; }
    }
    if (moving) run();
  }
  function run() {
    if (running || !on || document.hidden) return;
    running = true;
    if (now() - last > 100) last = now() - 16;
    requestAnimationFrame(frame);
  }

  function start() {
    try {
      lower = new Painter(document.getElementById('glassLower'), { ground: FRAG_GROUND, glass: FRAG_GLASS });
      upper = new Painter(document.getElementById('glassUpper'), { over: FRAG_OVER, veil: FRAG_VEIL, blur: FRAG_BLUR });
    } catch (e) {
      console.info('Beam draws its panels without WebGL:', e.message);
      root.classList.remove('gl');
      return;
    }
    over = soft = null;
    on = true;
    root.classList.add('gl');
    scene.pulseAt = now() - 24000 + 1400;
  }
  for (const id of ['glassLower', 'glassUpper']) {
    document.getElementById(id).addEventListener('webglcontextlost', (e) => { e.preventDefault(); on = false; root.classList.remove('gl'); });
    document.getElementById(id).addEventListener('webglcontextrestored', () => { start(); sync(); });
  }

  addEventListener('resize', () => { sync(); aim(); });
  document.addEventListener('visibilitychange', () => { if (!document.hidden) run(); });
  const pieceAt = (e) => { const el = e.target.closest?.('[data-swell], [data-glass]'); const own = el && (el.matches('[data-glass]') ? el : el.querySelector('[data-glass]')); return own && pieces.get(own.dataset.piece || own.id || own.dataset.glass); };
  let under = null;
  const lively = (s) => s && ['disc', 'pill', 'primary'].includes(s.kind);
  addEventListener('pointermove', (e) => {
    if (!on || calm.matches) return;
    // The highlight on every rim turns slowly toward the pointer.
    const x = e.clientX / innerWidth * 2 - 1;
    const a = -Math.PI / 2 - 0.62 + x * 0.55;
    scene.sunTo = [Math.cos(a), Math.sin(a)];
    const s = pieceAt(e);
    if (s !== under) {
      if (under) under.press = 1;
      if (lively(s)) s.press = s.kind === 'disc' ? 1.065 : 1.03;
      under = lively(s) ? s : null;
    }
    if (quality > 0.6 || under) run();
  }, { passive: true });
  addEventListener('pointerdown', (e) => {
    if (!on) return;
    const from = e.target.closest?.('[data-glass], button');
    if (from && !from.closest('.scrim')) { source = rectOf(from); sourceAt = now(); }
    const s = pieceAt(e);
    if (lively(s) && !calm.matches) { s.press = 0.94; run(); }
  }, { passive: true });
  addEventListener('pointerup', () => { if (under) { under.press = under.kind === 'disc' ? 1.065 : 1.03; run(); } }, { passive: true });
  addEventListener('scroll', () => sync(), { passive: true, capture: true });

  // Whatever changes in the page, the glass follows on the next frame.
  let asked = false;
  new MutationObserver((list) => {
    if (asked || !on || list.every(m => m.target.nodeName === 'CANVAS')) return;
    asked = true;
    requestAnimationFrame(() => { asked = false; sync(); });
  }).observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true });

  start();
  return { sync, tell, get on() { return on; }, grow: (el) => { source = rectOf(el); sourceAt = now(); }, bump: (key) => { const s = pieces.get(key); if (s) { s.swell.v = 1.6; run(); } } };
})();
