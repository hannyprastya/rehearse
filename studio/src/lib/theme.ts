import { flushSync } from "react-dom";

/** Whether the person asked their system for less motion. */
export const lessMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/** Makes a change to the whole page, uncovered in a circle that grows from a place on it; at once where that can't be. */
export function uncover(from: Element, change: () => void) {
  if (!document.startViewTransition || lessMotion()) return change();
  const b = from.getBoundingClientRect();
  const [x, y] = [b.left + b.width / 2, b.top + b.height / 2];
  const far = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y));
  const seen = document.startViewTransition(() => flushSync(change));
  seen.ready.then(
    () =>
      document.documentElement.animate(
        { clipPath: [`circle(0px at ${x}px ${y}px)`, `circle(${far}px at ${x}px ${y}px)`] },
        { duration: 450, easing: "cubic-bezier(.3,.7,.2,1)", pseudoElement: "::view-transition-new(root)" },
      ),
    // Skipped, as when the page is hidden: the change is made all the same.
    () => {},
  );
}
