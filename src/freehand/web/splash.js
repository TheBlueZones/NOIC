/* The sidebar, the opening animation and the welcome page all use the same pair of themed images. */
(function splash() {
  "use strict";
  const root = document.documentElement;
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const duration = 1100;
  function rise(brand, ms = duration) {
    // A shallow wave crosses the letters without changing the gradients or the water inside the O.
    return brand.animate([
      { clipPath: "ellipse(90% 110% at 15% 210%)", opacity: 0, transform: "translateY(6%)" },
      { clipPath: "ellipse(90% 110% at 40% 163%)", opacity: 1, transform: "translateY(2%)", offset: .45 },
      { clipPath: "ellipse(100% 145% at 60% 108%)", opacity: 1, transform: "translateY(0)" },
    ], { duration: ms, easing: "ease-in-out" });
  }

  let started = -Infinity;
  window.freehandWelcomeMotion = (brand) => {
    if (navigator.webdriver || reduced.matches || root.classList.contains("splashing") || !brand.animate) return;
    // A project can redraw the welcome page while it loads. Continue the same wave across the redraw.
    const now = performance.now();
    if (now - started >= duration) started = now;
    rise(brand).currentTime = now - started;
  };

  const key = "noic.splashed";
  try {
    if (sessionStorage.getItem(key)) return;
    sessionStorage.setItem(key, "1");
  } catch { /* storage refused: show it */ }
  const logo = document.querySelector("#side .logo");
  if (navigator.webdriver || reduced.matches || !logo?.animate) return;

  const overlay = document.createElement("div"), brand = logo.cloneNode(true);
  overlay.id = "splash";
  overlay.setAttribute("aria-hidden", "true");
  overlay.append(brand);
  document.body.prepend(overlay);
  root.classList.add("splashing");

  const reveal = rise(brand, 740);
  const skip = () => reveal.finish();
  overlay.addEventListener("pointerdown", skip, { once: true });
  window.addEventListener("keydown", skip, { once: true });
  function finish() {
    window.removeEventListener("keydown", skip);
    root.classList.remove("splashing");
    overlay.remove();
  }
  // A failed or suspended animation must never leave the page covered.
  const timeout = setTimeout(finish, 5000);
  reveal.finished.then(() => {
    if (!overlay.isConnected) return;
    window.removeEventListener("keydown", skip);
    overlay.style.pointerEvents = "none";
    const from = brand.getBoundingClientRect(), to = logo.getBoundingClientRect();
    const visible = !logo.closest('[aria-hidden="true"]') && to.width && to.right > 0 && to.left < innerWidth
      && to.bottom > 0 && to.top < innerHeight;
    const landing = visible ? {
      transform: `translate(${to.left - from.left}px, ${to.top - from.top}px) scale(${to.width / from.width})`,
    } : { opacity: 0, transform: "scale(.96)" };
    const flight = { duration: 460, easing: "ease-in-out", fill: "forwards" };
    // Keep the logo clear of the sign-in buttons while it still occupies the center of the page.
    const backgroundColor = getComputedStyle(overlay).backgroundColor;
    overlay.animate([{ backgroundColor }, { backgroundColor, offset: .5 },
      { backgroundColor: "transparent" }], flight);
    return brand.animate([{}, landing], flight).finished;
  }).catch(() => {}).finally(() => {
    clearTimeout(timeout);
    finish();
  });
})();
