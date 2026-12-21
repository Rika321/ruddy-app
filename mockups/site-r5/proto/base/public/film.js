// The how-it-works film: CSS animations (film.css) driven from here.
// It waits off screen, starts from the top the first time it is seen, pauses
// while scrolled away, and its chapter buttons seek. Reduced motion shows the
// last chapter, still.
(() => {
  const film = document.querySelector("[data-film]");
  if (!film || !film.getAnimations) return;

  const stage = film.querySelector(".film-stage");
  const toggle = film.querySelector("[data-film-toggle]");
  const animations = () => film.getAnimations({ subtree: true });
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;

  let userPaused = still;
  let started = false;
  let onScreen = false;

  const seek = (seconds) => animations().forEach((a) => { a.currentTime = seconds * 1000; });

  const render = () => {
    const run = onScreen && !userPaused;
    animations().forEach((a) => (run ? a.play() : a.pause()));
    film.classList.toggle("is-paused", userPaused);
    toggle.setAttribute("aria-label", userPaused ? "Play" : "Pause");
  };

  toggle.addEventListener("click", () => {
    userPaused = !userPaused;
    render();
  });

  film.querySelectorAll("[data-seek]").forEach((button) => {
    button.addEventListener("click", () => {
      started = true;
      seek(Number(button.dataset.seek));
      render();
    });
  });

  seek(still ? 18.4 : 0);
  render();

  new IntersectionObserver(([entry]) => {
    onScreen = entry.isIntersecting;
    if (onScreen && !started) {
      started = true;
      if (!still) seek(0);
    }
    render();
  }, { threshold: 0.35 }).observe(stage);
})();
