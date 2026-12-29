// Runs before the page's own scripts. Dresses the player in the chosen look and gives it window
// buttons. It changes looks only: playback, adverts and requests stay Spotify's own.
(() => {
  if (window !== top) return;
  const host = message => window.chrome.webview.postMessage(message);
  const styled = /(^|\.)spotify\.com$/.test(location.hostname);

  const add = (parent, tag, properties = {}) => parent.appendChild(Object.assign(document.createElement(tag), properties));
  const once = job => (document.documentElement ? job() : new MutationObserver((_, watch) => {
    if (document.documentElement) { watch.disconnect(); job(); }
  }).observe(document, { childList: true }));

  // Many colours are written into Spotify's rules instead of named. Each dark shade becomes the
  // light one with the same job, in the rule itself, so what wins over what stays the same.
  const paints = ["background-color", "color", "fill", "border-color", "border-top-color", "border-bottom-color"];
  const read = value => {
    value = value.replace(/^white$/, "rgb(255, 255, 255)").replace(/^black$/, "rgb(0, 0, 0)");
    const lab = /^lab\(([\d.]+)%? (-?[\d.]+)%? (-?[\d.]+)%?(?: \/ ([\d.]+))?\)$/.exec(value);
    if (lab) {
      const level = Math.round((((Number(lab[1]) + 16) / 116) ** 3) ** (1 / 2.2) * 255);
      return { r: level, g: level, b: level, alpha: Number(lab[4] ?? 1), grey: Math.abs(lab[2]) + Math.abs(lab[3]) < 6 };
    }
    const parts = /^rgba?\((\d+), (\d+), (\d+)(?:, ([\d.]+))?\)$/.exec(value);
    if (!parts) return null;
    const [r, g, b] = parts.slice(1, 4).map(Number);
    return { r, g, b, alpha: Number(parts[4] ?? 1), grey: Math.max(r, g, b) - Math.min(r, g, b) < 10 };
  };
  const lighter = (paint, { r, g, b, alpha, grey }) => {
    if (!grey) return g > 170 && r < 80 && b < 140 ? "var(--accent)" : null;
    if (alpha === 0) return null;
    if (paint === "background-color") {
      if (alpha < 1) return r > 200 && alpha < 0.75 ? `rgb(0 0 0 / ${(alpha * 0.6).toFixed(3)})` : null;
      if (r > 200) return "var(--ink)";
      return r < 10 ? "var(--page)" : r < 45 ? "var(--card)" : r < 100 ? "var(--background-press)" : null;
    }
    if (paint.startsWith("border")) return r > 200 ? "var(--line)" : r < 100 ? "var(--line)" : null;
    if (r > 235) return alpha > 0.85 ? "var(--text-base)" : "var(--text-subdued)";
    return r > 135 ? "var(--text-subdued)" : null;
  };
  // On the user's own theme only what is written in as grey or green has to change.
  const themed = (paint, { r, alpha, grey, g, b }) => {
    if (!grey) return g > 170 && r < 80 && b < 140 ? "var(--accent)" : null;
    if (paint === "background-color") return alpha === 1 && r < 60 ? "var(--main)" : alpha === 1 && r < 100 ? "var(--faint)" : null;
    return paint === "color" && r > 135 && r < 235 ? "var(--subtext)" : null;
  };
  const recolor = { light: lighter, custom: themed }[LOOK];
  // Fades run into white, and shadows need far less weight on it.
  const fade = image => image.replace(/rgba?\(18, 18, 18/g, match => match.replace("18, 18, 18", "255, 255, 255")).replace(/#121212/g, "#ffffff");
  const lift = shadow => shadow.replace(/rgb\(18, 18, 18\)/g, "var(--card)")
    .replace(/rgba\(0, 0, 0, ([\d.]+)\)/g, (_, alpha) => `rgba(0, 0, 0, ${(alpha * 0.4).toFixed(3)})`);
  const mend = (style, name, change) => {
    const from = style.getPropertyValue(name);
    const to = from && change(from);
    if (to !== from) style.setProperty(name, to, style.getPropertyPriority(name));
  };
  const relight = rules => {
    for (const rule of rules) {
      if (rule.style && rule.selectorText) {
        const dark = read(rule.style.getPropertyValue("color"));
        for (const paint of paints) {
          const from = read(rule.style.getPropertyValue(paint));
          const to = from && recolor(paint, from);
          if (!to) continue;
          rule.style.setProperty(paint, to, rule.style.getPropertyPriority(paint));
          // Black text on a white button turns white with the button.
          if (to === "var(--ink)" && dark && dark.grey && dark.r < 40) rule.style.setProperty("color", "#fff");
        }
        if (LOOK === "light") {
          if (rule.style.backgroundImage.includes("--background-noise")) rule.style.setProperty("background", "none", "important");
          for (const name of ["background-image", "--carousel-start-chevron-gradient", "--carousel-end-chevron-gradient"]) mend(rule.style, name, fade);
          mend(rule.style, "box-shadow", lift);
        }
      }
      if (rule.cssRules) relight(rule.cssRules);
    }
  };
  // Without Spotify's service worker, so on a first visit, stylesheets may be used but not read.
  // Fetched again they may be, and a copy takes the original's place.
  const copy = async link => {
    const css = await (await fetch(link.href)).text();
    const sheet = document.createElement("style");
    sheet.textContent = css.replace(/url\((["']?)(?!data:|https?:|#|["'])/g, `url($1${new URL(".", link.href)}`);
    link.after(sheet);
    relight(sheet.sheet.cssRules);
    link.disabled = true;
  };
  document.addEventListener("load", event => {
    const link = event.target;
    if (!recolor || link.tagName !== "LINK" || !link.sheet) return;
    try { relight(link.sheet.cssRules); } catch { copy(link).catch(() => {}); }
  }, true);

  once(() => {
    document.documentElement.dataset.site = location.hostname;
    if (styled) add(document.documentElement, "style", { textContent: PAGE_CSS });
    const frame = add(document.documentElement, "ksuite-window");
    const inside = frame.attachShadow({ mode: "closed" });
    add(inside, "style", { textContent: WINDOW_CSS });
    if (location.hostname !== "open.spotify.com") add(inside, "div", { className: "drag" });
    const row = add(inside, "div", { className: "row" });
    for (const [message, label, glyph] of [["minimise", "Minimize", "\uE921"], ["maximise", "Maximize", "\uE922"], ["close", "Close", "\uE8BB"]]) {
      add(row, "button", { title: label, textContent: glyph, tabIndex: -1, onclick: () => host(message) });
    }
  });
})();
