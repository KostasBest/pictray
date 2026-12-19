// Runs inside Immich's web page. Hides Immich's own sidebar and top bar, because Pictray has its own,
// and takes over font, corners and background. Everything else stays Immich's.
//
// __ORIGIN__ and __CSS__ are filled in by src/gallery.rs. This script has no access to the app: it only
// leaves its state in window.__pictray, and the app reads it.
//
//   "fits"   our styles are on and the page looks right
//   "plain"  Immich has changed, so the page is shown untouched
//   "wait"   not decided yet, or a page without Immich's bars (sign-in)
(() => {
  if (window.top !== window || location.origin !== __ORIGIN__ || window.__pictray) return;
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(__CSS__);
  const state = (window.__pictray = { state: "wait", restyle: (css) => sheet.replaceSync(css) });

  const on = () => {
    if (!document.adoptedStyleSheets.includes(sheet)) {
      document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
    }
  };
  const off = () => {
    document.adoptedStyleSheets = document.adoptedStyleSheets.filter((s) => s !== sheet);
  };
  const giveUp = () => {
    state.state = "plain";
    off();
  };

  // On from the first moment, so Immich's bars never flash.
  on();

  let wrongSince = 0;
  const check = () => {
    if (state.state === "plain") return;
    const bar = document.getElementById("dashboard-navbar");
    const side = document.getElementById("sidebar");
    const main = document.querySelector("main");
    let right;
    if (bar && side && main) {
      const r = main.getBoundingClientRect();
      right =
        !bar.offsetParent && !side.offsetParent &&
        Math.abs(r.left) <= 2 && Math.abs(r.top) <= 2 &&
        r.width >= innerWidth - 4 && r.height >= innerHeight - 4;
      if (right) state.state = "fits";
    } else if (bar || side) {
      right = false;
    } else {
      // The photo page always has both bars. Other pages may come without.
      right = location.pathname !== "/photos" || !main;
    }
    if (right) wrongSince = 0;
    else if (!wrongSince) wrongSince = performance.now();
    // Give the page time to finish before deciding that it has changed.
    else if (performance.now() - wrongSince > 3000) giveUp();
  };
  setInterval(check, 500);
})();
