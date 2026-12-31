import { useLayoutEffect, useRef } from "react";
import { cn } from "../../lib/utils";

/**
 * The colour behind the one that is on, in a row or a list: it glides there when another is. Put it
 * first in what holds them, which must be `relative`, with the ones over it `relative` too.
 */
export function Glide({ to, className }: { /** What it goes to, as a CSS selector. */ to: string; className?: string }) {
  const ref = useRef<HTMLSpanElement | null>(null);
  useLayoutEffect(() => {
    const own = ref.current;
    const room = own?.parentElement;
    if (!own || !room) return;
    let shown = false;
    let leaving = 0;
    let wide = room.clientWidth;
    const place = (jump: boolean) => {
      const at = room.querySelector<HTMLElement>(to);
      if (!at || at.offsetWidth === 0) {
        own.style.opacity = "0";
        // Another may be on in a moment, as the next step of a run is: it glides there still.
        window.clearTimeout(leaving);
        leaving = window.setTimeout(() => {
          shown = false;
          // Unseen, it takes no room: it would have what holds it scroll.
          own.style.width = own.style.height = "0";
        }, 200);
        return;
      }
      window.clearTimeout(leaving);
      // By layout, not by what is drawn: that may be moving, as the page it is in comes in.
      let [x, y] = [0, 0];
      for (let e: HTMLElement | null = at; e && e !== room; e = e.offsetParent as HTMLElement | null) {
        x += e.offsetLeft;
        y += e.offsetTop;
      }
      const still = jump || !shown;
      if (still) own.style.transition = "none";
      own.style.transform = `translate(${x}px, ${y}px)`;
      own.style.width = `${at.offsetWidth}px`;
      own.style.height = `${at.offsetHeight}px`;
      own.style.opacity = "1";
      if (still) {
        void own.offsetWidth;
        own.style.transition = "";
      }
      shown = true;
    };
    place(true);
    const changed = new MutationObserver(() => place(false));
    changed.observe(room, { attributes: true, attributeFilter: ["data-state", "data-on"], childList: true, subtree: true });
    // Narrower or wider, it stays under what it is behind; it glides only for another.
    const sized = new ResizeObserver(() => {
      const jump = room.clientWidth !== wide;
      wide = room.clientWidth;
      place(jump);
    });
    sized.observe(room);
    return () => {
      window.clearTimeout(leaving);
      changed.disconnect();
      sized.disconnect();
    };
  }, [to]);
  return <span ref={ref} aria-hidden="true" className={cn("glide pointer-events-none absolute top-0 left-0 opacity-0", className)} />;
}
