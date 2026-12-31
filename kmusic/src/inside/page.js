// Dresses Spotify in the look that was chosen in the suite, and follows every change of it at once. It changes
// looks only: playing, requests and adverts between songs stay Spotify's own.
(() => {
  if (window !== top || window.ksuite) return;
  window.ksuite = true;
  const HOME = "/ksuite/";
  const root = document.documentElement;
  let look = {}, turn = 0, timer, changed = 0;

  const fresh = path => fetch(`${HOME}${path}?${Date.now()}`, { cache: "no-store" });
  const back = () => document.getElementById("ksuite-back") ?? document.body.insertBefore(Object.assign(document.createElement("div"), { id: "ksuite-back" }), document.body.firstChild);

  const settle = piece => {
    for (const old of [...back().children]) if (old !== piece) {
      old.classList.remove("is-there");
      setTimeout(() => { old.remove(); if (old.held) URL.revokeObjectURL(old.held); }, 1000);
    }
    requestAnimationFrame(() => piece.classList.add("is-there"));
  };
  const fail = piece => piece.remove();

  const film = ({ name }) => {
    const piece = Object.assign(document.createElement("video"), { muted: true, loop: true, autoplay: true, playsInline: true, disablePictureInPicture: true });
    piece.defaultPlaybackRate = piece.playbackRate = look.speed;
    piece.oncanplay = () => { piece.oncanplay = null; piece.playbackRate = look.speed; settle(piece); rest(); };
    // Spotify hands out films without saying what they are, and the player wants to know.
    piece.onerror = async () => {
      piece.onerror = () => fail(piece);
      piece.held = URL.createObjectURL(new Blob([await (await fetch(HOME + name)).blob()], { type: name.endsWith("webm") ? "video/webm" : "video/mp4" }));
      piece.src = piece.held;
    };
    piece.src = HOME + name;
    back().append(piece);
  };
  const still = address => {
    if (look.tile) {
      const piece = document.createElement("div");
      piece.style.background = `url("${address}")`;
      back().append(piece);
      return settle(piece);
    }
    const piece = Object.assign(new Image(), { src: address, onload: () => settle(piece), onerror: () => fail(piece) });
    back().append(piece);
  };

  const show = () => {
    clearTimeout(timer);
    if (look.behind === "nothing") return document.getElementById("ksuite-back")?.remove();
    back().classList.toggle("drifts", look.drift);
    if (look.behind === "the cover") return cover(true);
    const all = look.behind === "my own" ? look.back : [];
    if (!all.length) return [...back().children].forEach(fail);
    const one = all[turn++ % all.length];
    one.film ? film(one) : still(HOME + one.name);
    if (all.length > 1 && look.every) timer = setTimeout(show, look.every * 60_000);
  };

  // The cover of the song that plays, in the largest size there is.
  let seen;
  const cover = again => {
    const picture = document.querySelector('[data-testid="now-playing-widget"] img');
    const address = picture?.src.replace("ab67616d00004851", "ab67616d0000b273").replace("ab67616d00001e02", "ab67616d0000b273");
    if (!address || address === seen && !again) return;
    seen = address;
    if (look.behind === "the cover") still(address);
    if (look.cover) tint(picture.src);
  };

  // The liveliest colour of a cover. Grey ones say nothing, so the look's own colour stays.
  const tint = address => {
    const picture = Object.assign(new Image(), { crossOrigin: "anonymous", src: address });
    picture.onload = () => {
      const canvas = Object.assign(document.createElement("canvas"), { width: 24, height: 24 });
      const brush = canvas.getContext("2d");
      brush.drawImage(picture, 0, 0, 24, 24);
      const { data } = brush.getImageData(0, 0, 24, 24), sums = new Map();
      for (let i = 0; i < data.length; i += 4) {
        const [r, g, b] = data.slice(i, i + 3), high = Math.max(r, g, b), span = high - Math.min(r, g, b);
        if (span < 40 || high < 60) continue;
        const hue = Math.round((high === r ? (g - b) / span + 6 : high === g ? (b - r) / span + 2 : (r - g) / span + 4) % 6 * 2) % 12;
        const sum = sums.get(hue) ?? { weight: 0, r: 0, g: 0, b: 0 };
        sums.set(hue, { weight: sum.weight + span, r: sum.r + r * span, g: sum.g + g * span, b: sum.b + b * span });
      }
      const best = [...sums.values()].sort((a, b) => b.weight - a.weight)[0];
      if (!best) return root.style.removeProperty("--k-cover");
      let parts = [best.r, best.g, best.b].map(part => part / best.weight);
      const light = (parts[0] * .299 + parts[1] * .587 + parts[2] * .114) / 255;
      // Letters in this colour have to be read on the panels.
      const wanted = look.dark ? Math.max(light, .52) : Math.min(light, .46);
      parts = parts.map(part => look.dark ? part + (255 - part) * (wanted - light) / (1 - light || 1) : part * wanted / (light || 1));
      root.style.setProperty("--k-cover", `rgb(${parts.map(Math.round).join(" ")})`);
    };
  };

  // Nothing moves while nobody sees it.
  const rest = () => {
    const rests = look.rest && document.hidden;
    document.querySelectorAll("#ksuite-back video").forEach(piece => rests ? piece.pause() : piece.play().catch(() => {}));
    document.getElementById("ksuite-back")?.getAnimations({ subtree: true }).forEach(motion => rests ? motion.pause() : motion.play());
  };
  document.addEventListener("visibilitychange", rest);
  addEventListener("blur", () => { changed = Date.now(); });

  const follow = async () => {
    if (!document.hidden) try {
      const next = await (await fresh("look.json")).json();
      if (next.mark !== look.mark) {
        const old = look;
        look = next;
        changed = Date.now();
        if (old.mark) {
          const sheet = document.getElementById("ksuite-look"), now = Object.assign(sheet.cloneNode(), { href: `${HOME}look.css?${look.mark}` });
          now.onload = () => sheet.remove();
          sheet.after(now);
        }
        if (!look.cover) root.style.removeProperty("--k-cover");
        const same = ["behind", "back", "tile", "speed", "every"].every(name => JSON.stringify(old[name]) === JSON.stringify(look[name]));
        if (!same) { turn = 0; show(); } else back().classList.toggle("drifts", look.drift);
        if (look.cover && !old.cover) cover(true);
      }
    } catch { /* Spotify is being dressed right now. The next look finds everything in place. */ }
    // Whoever changes something will change more.
    setTimeout(follow, Date.now() - changed < 60_000 ? 1200 : 5000);
  };

  // Spotify cannot open Kify's window by itself, so it asks the bar of the suite to.
  const BRUSH = '<svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M13.6 2.4c-.7-.7-1.7-.5-2.4.2L6.6 7.7l1.7 1.7 5.1-4.6c.7-.7.9-1.7.2-2.4zM5.6 8.9c-1.3 0-2.2.9-2.3 2.1-.1 1-.6 1.6-1.4 1.9.8.7 1.9 1 2.9 1 1.7 0 3-1.1 3-2.7L5.6 8.9z"/></svg>';
  const brush = Object.assign(document.createElement("button"), { id: "ksuite-brush", type: "button", title: "Customize Kify", innerHTML: BRUSH });
  brush.setAttribute("aria-label", brush.title);
  brush.onclick = async () => {
    try {
      await fetch(look.door, { method: "POST", mode: "no-cors" });
    } catch {
      brush.title = "Kify's looks open from the brush in the music card of the bar";
      brush.classList.add("is-stuck");
      setTimeout(() => brush.classList.remove("is-stuck"), 600);
    }
  };
  const offer = () => {
    const place = document.querySelector('[data-testid="user-widget-link"]')?.parentElement;
    if (look.door && place && brush.nextElementSibling !== place) place.before(brush);
  };

  const begin = () => {
    follow();
    // Songs change rarely, and the bar changes often, so one glance per second is less work than listening to it.
    setInterval(() => {
      if (document.hidden) return;
      offer();
      if (look.behind === "the cover" || look.cover) cover();
      if (look.turns) root.classList.toggle("ksuite-plays", /paus/i.test(document.querySelector('[data-testid="control-button-playpause"]')?.getAttribute("aria-label") ?? ""));
    }, 1000);
  };
  document.body ? begin() : document.addEventListener("DOMContentLoaded", begin);
})();
