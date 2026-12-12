/* Rustle landing: motion. GSAP + ScrollTrigger + Lenis for scroll, raw WebGL for the hero spotlight.
   Everything is readable without JS; with reduced motion nothing moves and nothing stays hidden. */
(() => {
  'use strict';

  const root = document.documentElement;
  const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const hasGsap = Boolean(window.gsap && window.ScrollTrigger);
  if (!hasGsap) root.classList.remove('js');

  // Nav turns solid once the page moves.
  const nav = document.querySelector('.nav');
  const onNav = () => {
    nav.classList.toggle('is-solid', window.scrollY > 24);
    nav.classList.toggle('past-hero', window.scrollY > window.innerHeight * 0.8);
  };
  addEventListener('scroll', onNav, { passive: true });
  onNav();

  // "phones" is split into letters for the trust section; screen readers get the word once.
  const net = document.querySelector('.net');
  if (net) {
    const word = net.textContent;
    net.textContent = '';
    const sr = document.createElement('span');
    sr.className = 'sr-only';
    sr.textContent = word;
    net.append(sr);
    for (const c of word) {
      const s = document.createElement('span');
      s.className = 'ch';
      s.textContent = c;
      s.setAttribute('aria-hidden', 'true');
      net.append(s);
    }
  }

  const spot = initSpotlight();

  if (!hasGsap) return;
  const { gsap, ScrollTrigger } = window;
  gsap.registerPlugin(ScrollTrigger);

  // Smooth scroll, driven by GSAP's ticker so pinned scenes stay in step.
  let lenis = null;
  if (!reduce && window.Lenis) {
    lenis = new window.Lenis({ lerp: 0.1 });
    lenis.on('scroll', ScrollTrigger.update);
    gsap.ticker.add((t) => lenis.raf(t * 1000));
    gsap.ticker.lagSmoothing(0);
  }

  for (const a of document.querySelectorAll('a[href^="#"]')) {
    a.addEventListener('click', (e) => {
      const id = a.getAttribute('href');
      const el = id === '#top' ? null : document.querySelector(id);
      if (id !== '#top' && !el) return;
      e.preventDefault();
      if (lenis) lenis.scrollTo(el || 0, { duration: 1.4 });
      else (el || document.body).scrollIntoView({ behavior: reduce ? 'auto' : 'smooth' });
      if (el && id === '#main') { el.setAttribute('tabindex', '-1'); el.focus({ preventScroll: true }); }
    });
  }

  const mm = gsap.matchMedia();

  mm.add({ motion: '(prefers-reduced-motion: no-preference)', wide: '(min-width: 900px)' }, (ctx) => {
    const { motion, wide } = ctx.conditions;
    if (!motion) {
      // Reduced motion: final, readable states.
      document.querySelectorAll('.states li').forEach((li) => li.classList.add('is-on'));
      document.querySelectorAll('.steps li').forEach((li) => li.classList.add('lit'));
      return;
    }
    heroIn();
    heroScroll();
    rest(wide);
    game();
    app();
    trust();
    install(wide);
    footer();
  });

  // ---------- 01 hero ----------
  function heroIn() {
    const tl = gsap.timeline({ defaults: { ease: 'expo.out' }, delay: 0.1 });
    tl.fromTo('.h1 .line > span', { yPercent: 105, y: 0 }, { yPercent: 0, y: 0, duration: 1.2, stagger: 0.09 })
      .from('.coin', { scale: 0.86, autoAlpha: 0, filter: 'blur(14px)', duration: 1.6, clearProps: 'filter' }, 0.1)
      .fromTo('[data-enter]', { autoAlpha: 0, y: 16 }, { autoAlpha: 1, y: 0, duration: 0.9, stagger: 0.08 }, 0.45)
      .from('.pchip', { autoAlpha: 0, scale: 0.9, duration: 0.6, stagger: 0.12 }, 0.9);
    if (spot) tl.to(spot.state, { intro: 1, duration: 1.8, ease: 'power2.out' }, 0.2);
  }

  function heroScroll() {
    gsap.timeline({
      scrollTrigger: {
        trigger: '.hero', start: 'top top', end: 'bottom top', scrub: true,
        onUpdate: (s) => { if (spot) spot.state.cool = s.progress; },
      },
    })
      .to('.coin', { yPercent: 16, rotate: -10, ease: 'none' }, 0)
      .to('.coin-p', { opacity: 1, ease: 'none' }, 0);
  }

  // ---------- 02 rest: tiles cool and drop to the Asleep shelf ----------
  function rest(wide) {
    const sec = document.querySelector('.rest');
    const tiles = gsap.utils.toArray('.shelf-awake .tile');
    const movers = tiles.filter((t) => t.classList.contains('mover'));
    const stays = tiles.filter((t) => !t.classList.contains('mover'));
    const slots = gsap.utils.toArray('.rest .slot');
    const states = gsap.utils.toArray('.states li');

    // Untransformed position, so values stay right when ScrollTrigger re-measures mid-scroll.
    const base = (el) => {
      const r = el.getBoundingClientRect();
      return { x: r.left - (gsap.getProperty(el, 'x') || 0), y: r.top - (gsap.getProperty(el, 'y') || 0) };
    };
    const to = (el, target) => ({
      x: () => base(target).x - base(el).x,
      y: () => base(target).y - base(el).y,
    });

    const tl = gsap.timeline({
      defaults: { ease: 'power2.inOut' },
      scrollTrigger: wide
        ? { trigger: sec, start: 'top top', end: '+=170%', pin: true, scrub: 0.6, invalidateOnRefresh: true }
        : { trigger: '.shelves', start: 'top 70%', toggleActions: 'play none none reverse', invalidateOnRefresh: true },
      onUpdate() {
        const p = this.progress();
        const i = p < 0.12 ? 0 : p < 0.7 ? 1 : 2;
        states.forEach((li, k) => li.classList.toggle('is-on', k === i));
      },
    });
    if (!wide) tl.timeScale(1.5);

    tl.to({}, { duration: 0.3 });
    movers.forEach((t, i) => {
      const ems = t.querySelectorAll('.ts em');
      const at = 0.3 + i * 1.1;
      tl.to(t.querySelector('.cool'), { opacity: 1, duration: 0.5, ease: 'none' }, at)
        .to(ems[0], { opacity: 0, duration: 0.2 }, at + 0.15)
        .to(ems[1], { opacity: 1, duration: 0.2 }, at + 0.2)
        .to(t, { ...to(t, slots[Number(t.dataset.to)]), duration: 0.7 }, at + 0.35)
        .to('.ram-back', { scaleX: (i + 1) / movers.length, duration: 0.5, ease: 'power1.out' }, at + 0.7);
      if (t.dataset.end === 'asleep') {
        tl.to(ems[1], { opacity: 0, duration: 0.2 }, at + 1)
          .to(ems[2], { opacity: 1, duration: 0.2 }, at + 1.05);
      }
    });
    // The awake shelf closes up: the apps still working slide into one row.
    const end = 0.3 + movers.length * 1.1;
    tl.to(stays[1], { ...to(stays[1], movers[0]), duration: 0.6 }, end)
      .to(stays[2], { ...to(stays[2], stays[1]), duration: 0.6 }, end + 0.08)
      .to({}, { duration: 0.5 });
  }

  // ---------- 03 game mode: the page warms, the card ticks ----------
  function game() {
    ScrollTrigger.create({
      trigger: '.game', start: 'top 55%', end: 'bottom 45%',
      onToggle: (s) => root.classList.toggle('is-game', s.isActive),
    });
    gsap.fromTo('.game-ground img', { xPercent: -3, scale: 1.08 }, {
      xPercent: 3, scale: 1, ease: 'none',
      scrollTrigger: { trigger: '.game', start: 'top bottom', end: 'bottom top', scrub: true },
    });

    const steps = gsap.utils.toArray('.boost-steps li');
    const ticks = gsap.utils.toArray('.boost-steps path');
    gsap.set(steps, { opacity: 0.35 });
    gsap.set(ticks, { strokeDashoffset: 13 });

    gsap.timeline({ scrollTrigger: { trigger: '.game', start: 'top 60%', toggleActions: 'play none none reverse' } })
      .from('.game-coin', { scale: 0.5, rotate: -140, autoAlpha: 0, duration: 1.4, ease: 'back.out(1.4)' })
      .from('.boost', { y: 40, autoAlpha: 0, duration: 0.8, ease: 'expo.out' }, 0.1)
      .to(steps, { opacity: 1, duration: 0.3, stagger: 0.28 }, 0.5)
      .to(ticks, { strokeDashoffset: 0, duration: 0.35, stagger: 0.28, ease: 'power2.out' }, 0.55)
      .from('.boost-foot', { autoAlpha: 0, duration: 0.5 });
  }

  // ---------- 04 the app: real screenshots slide into their frames ----------
  function app() {
    gsap.fromTo('.shot-main',
      { clipPath: 'inset(14% 8% 0% 8% round 16px)', y: 80 },
      { clipPath: 'inset(0% 0% 0% 0% round 16px)', y: 0, ease: 'none',
        scrollTrigger: { trigger: '.app', start: 'top 85%', end: 'top 15%', scrub: 0.5 } });
    gsap.fromTo('.shot-side', { y: 160, x: 40, autoAlpha: 0 }, {
      y: 0, x: 0, autoAlpha: 1, ease: 'none',
      scrollTrigger: { trigger: '.app', start: 'top 70%', end: 'top 10%', scrub: 0.5 },
    });
  }

  // ---------- 05 trust: "phones" sets letter by letter, then oxidises ----------
  function trust() {
    gsap.timeline({ scrollTrigger: { trigger: '.trust', start: 'top 60%', toggleActions: 'play none none reverse' } })
      .from('.net .ch', { yPercent: 70, rotate: 8, autoAlpha: 0, duration: 0.7, stagger: 0.05, ease: 'expo.out' })
      .from('.net', { color: '#f2ece6', duration: 0.9, ease: 'power1.inOut' }, 0.5)
      .fromTo('.promises li', { '--s': 0 }, { '--s': 1, duration: 0.9, stagger: 0.15, ease: 'expo.out' }, 0.3);
  }

  // ---------- 06 install: one rail draws across the three steps ----------
  function install(wide) {
    const steps = gsap.utils.toArray('.steps li');
    if (!wide) { steps.forEach((li) => li.classList.add('lit')); return; }
    gsap.to('.steps-rail span', {
      scaleX: 1, ease: 'none',
      scrollTrigger: {
        trigger: '.steps', start: 'top 82%', end: 'top 40%', scrub: 0.5,
        onUpdate: (s) => steps.forEach((li, k) => li.classList.toggle('lit', s.progress >= [0.02, 0.4, 0.75][k])),
      },
    });
  }

  function footer() {
    gsap.to('.word-p', { opacity: 1, ease: 'none', scrollTrigger: { trigger: '.foot', start: 'top 85%', end: 'bottom bottom', scrub: true } });
    gsap.fromTo('.foot-ground img', { yPercent: -10 }, {
      yPercent: 0, ease: 'none', scrollTrigger: { trigger: '.foot', start: 'top bottom', end: 'bottom bottom', scrub: true },
    });
  }

  // ---------- hero spotlight: copper woken out of patina under the pointer ----------
  function initSpotlight() {
    const hero = document.querySelector('.hero');
    const canvas = hero.querySelector('.g-gl');
    const imgA = hero.querySelector('.g-patina');
    const imgB = hero.querySelector('.g-copper img');
    const art = hero.querySelector('.hero-art');
    const chips = [...hero.querySelectorAll('.pchip')].map((el) => ({
      el, label: el.querySelector('b'), name: el.dataset.name, rest: el.dataset.rest, awake: false, x: 0, y: 0,
    }));

    const state = { intro: reduce ? 1 : 0, cool: 0 };
    let W = 0; let H = 0; let dpr = 1;
    let mx; let my; let tx; let ty;
    let lastMove = -1e9;
    let center = { x: 0, y: 0, r: 500 };
    let gl = null; let draw = null;
    let visible = true; let raf = 0; let last = 0;

    const measure = () => {
      const h = hero.getBoundingClientRect();
      const a = art.getBoundingClientRect();
      W = h.width; H = h.height;
      center = { x: a.left - h.left + a.width / 2, y: a.top - h.top + a.height / 2, r: a.width };
      for (const c of chips) {
        const r = c.el.getBoundingClientRect();
        c.x = r.left - h.left + r.width / 2;
        c.y = r.top - h.top + r.height / 2;
      }
      if (mx === undefined) { mx = tx = center.x; my = ty = center.y; }
      if (gl) {
        dpr = Math.min(window.devicePixelRatio || 1, 1.25);
        canvas.width = Math.round(W * dpr);
        canvas.height = Math.round(H * dpr);
        gl.viewport(0, 0, canvas.width, canvas.height);
      }
    };

    const radius = () => {
      const base = Math.min(Math.max(center.r * 0.78, 180), 440);
      return base * (0.3 + 0.7 * state.intro) * (1 - state.cool * 0.65);
    };

    const frame = (now) => {
      // Same glide at any refresh rate, and at the idle rate below.
      const k = 1 - 0.915 ** (Math.min(now - last, 100) / 16.7);
      last = now;
      if (now - lastMove > 2500) {
        const t = now / 1000;
        tx = center.x + Math.cos(t * 0.45) * center.r * 0.46;
        ty = center.y + Math.sin(t * 0.6) * center.r * 0.3;
      }
      mx += (tx - mx) * k;
      my += (ty - my) * k;
      const r = radius();
      for (const c of chips) {
        const awake = Math.hypot(c.x - mx, c.y - my) < r * 0.75;
        if (awake !== c.awake) {
          c.awake = awake;
          c.el.classList.toggle('is-awake', awake);
          c.label.textContent = `${c.name} · ${awake ? 'Working' : c.rest}`;
        }
      }
      if (draw) draw(now / 1000, r);
      else {
        hero.style.setProperty('--mx', `${mx}px`);
        hero.style.setProperty('--my', `${my}px`);
      }
    };

    // The light drifts slowly by itself: 30 frames a second is plenty until someone points at it.
    const loop = (now) => {
      raf = requestAnimationFrame(loop);
      const gap = now - lastMove > 2500 && state.intro === 1 ? 32 : 15;
      if (now - last >= gap) frame(now);
    };
    const start = () => { if (!raf && visible && !document.hidden && !reduce) raf = requestAnimationFrame(loop); };
    const stop = () => { cancelAnimationFrame(raf); raf = 0; };

    hero.addEventListener('pointermove', (e) => {
      if (e.pointerType !== 'mouse') return;
      const h = hero.getBoundingClientRect();
      tx = e.clientX - h.left;
      ty = e.clientY - h.top;
      lastMove = performance.now();
    });
    hero.addEventListener('pointerleave', () => { lastMove = -1e9; });
    new IntersectionObserver(([e]) => { visible = e.isIntersecting; if (visible) start(); else stop(); }).observe(hero);
    document.addEventListener('visibilitychange', () => (document.hidden ? stop() : start()));
    let rz = 0;
    addEventListener('resize', () => { clearTimeout(rz); rz = setTimeout(() => { measure(); if (reduce) frame(0); }, 120); });

    const ready = Promise.all([imgA, imgB].map((i) => (i.complete ? Promise.resolve() : i.decode().catch(() => {}))));
    ready.then(() => {
      try { gl = setupGL(); } catch (err) { gl = null; }
      if (gl) root.classList.add('has-gl');
      measure();
      frame(0);
      start();
    });

    function setupGL() {
      const g = canvas.getContext('webgl', { antialias: false, alpha: false, powerPreference: 'low-power' });
      if (!g || !imgA.naturalWidth || !imgB.naturalWidth) return null;
      const vs = 'attribute vec2 p;varying vec2 v;void main(){v=p*.5+.5;gl_Position=vec4(p,0.,1.);}';
      const fs = `precision mediump float;
varying vec2 v;
uniform sampler2D uA;uniform sampler2D uB;
uniform vec2 uRes;uniform vec2 uMouse;uniform vec2 uImg;uniform float uRad;uniform float uTime;
float h(vec2 p){return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
float n(vec2 p){vec2 i=floor(p),f=fract(p);vec2 u=f*f*(3.-2.*f);
return mix(mix(h(i),h(i+vec2(1.,0.)),u.x),mix(h(i+vec2(0.,1.)),h(i+vec2(1.,1.)),u.x),u.y);}
float fbm(vec2 p){float s=0.,a=.5;for(int i=0;i<4;i++){s+=a*n(p);p*=2.03;a*=.5;}return s;}
vec2 cover(vec2 uv){float rs=uRes.x/uRes.y,ri=uImg.x/uImg.y;vec2 s=rs>ri?vec2(1.,ri/rs):vec2(rs/ri,1.);return (uv-.5)*s+.5;}
void main(){
  vec2 px=v*uRes;
  float f=fbm(v*vec2(uRes.x/uRes.y,1.)*3.2+vec2(uTime*.03,-uTime*.02));
  float d=distance(px,uMouse)+(f-.5)*uRad*.9;
  float m=1.-smoothstep(uRad*.35,uRad,d);
  vec2 uv=cover(v);
  vec3 a=texture2D(uA,uv).rgb;
  vec3 b=texture2D(uB,uv+(uMouse/uRes-.5)*.012).rgb;
  float rim=smoothstep(.04,.5,m)*(1.-smoothstep(.5,.9,m));
  gl_FragColor=vec4(mix(a,b*1.08,m)+rim*vec3(.9,.55,.38)*.18,1.);
}`;
      const sh = (type, src) => {
        const s = g.createShader(type);
        g.shaderSource(s, src);
        g.compileShader(s);
        if (!g.getShaderParameter(s, g.COMPILE_STATUS)) throw new Error(g.getShaderInfoLog(s));
        return s;
      };
      const prog = g.createProgram();
      g.attachShader(prog, sh(g.VERTEX_SHADER, vs));
      g.attachShader(prog, sh(g.FRAGMENT_SHADER, fs));
      g.linkProgram(prog);
      if (!g.getProgramParameter(prog, g.LINK_STATUS)) throw new Error('link');
      g.useProgram(prog);

      const buf = g.createBuffer();
      g.bindBuffer(g.ARRAY_BUFFER, buf);
      g.bufferData(g.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), g.STATIC_DRAW);
      const loc = g.getAttribLocation(prog, 'p');
      g.enableVertexAttribArray(loc);
      g.vertexAttribPointer(loc, 2, g.FLOAT, false, 0, 0);

      const tex = (img, unit) => {
        const t = g.createTexture();
        g.activeTexture(g.TEXTURE0 + unit);
        g.bindTexture(g.TEXTURE_2D, t);
        g.pixelStorei(g.UNPACK_FLIP_Y_WEBGL, true);
        g.texImage2D(g.TEXTURE_2D, 0, g.RGB, g.RGB, g.UNSIGNED_BYTE, img);
        g.texParameteri(g.TEXTURE_2D, g.TEXTURE_MIN_FILTER, g.LINEAR);
        g.texParameteri(g.TEXTURE_2D, g.TEXTURE_MAG_FILTER, g.LINEAR);
        g.texParameteri(g.TEXTURE_2D, g.TEXTURE_WRAP_S, g.CLAMP_TO_EDGE);
        g.texParameteri(g.TEXTURE_2D, g.TEXTURE_WRAP_T, g.CLAMP_TO_EDGE);
      };
      tex(imgA, 0);
      tex(imgB, 1);
      const u = (name) => g.getUniformLocation(prog, name);
      g.uniform1i(u('uA'), 0);
      g.uniform1i(u('uB'), 1);
      g.uniform2f(u('uImg'), imgA.naturalWidth, imgA.naturalHeight);
      const uRes = u('uRes'); const uMouse = u('uMouse'); const uRad = u('uRad'); const uTime = u('uTime');

      draw = (t, r) => {
        g.uniform2f(uRes, canvas.width, canvas.height);
        g.uniform2f(uMouse, mx * dpr, (H - my) * dpr);
        g.uniform1f(uRad, r * dpr);
        g.uniform1f(uTime, t);
        g.drawArrays(g.TRIANGLE_STRIP, 0, 4);
      };
      return g;
    }

    return { state };
  }
})();
