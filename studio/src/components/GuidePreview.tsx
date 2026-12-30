import { useEffect, useRef, useState } from "react";
import { cn } from "../lib/utils";

/** What a guide's page tells the page around it: which moment it shows, in seconds. */
interface Shows {
  guide: "shows";
  at: number;
}

const isShows = (d: unknown): d is Shows =>
  typeof d === "object" && d !== null && (d as Shows).guide === "shows" && typeof (d as Shows).at === "number";

/**
 * A guide's own page, playing. It runs apart from this one: its frame has no origin, so it can read
 * nothing here, and all that passes between them is the moment shown. When the look changes, the page
 * there is stays until the new one has drawn itself.
 */
export function GuidePreview({
  page,
  from,
  seek,
  title,
  onShown,
}: {
  page: string;
  /** The moment to start at. */
  from: number;
  /** Set to go to a moment: a new object each time. */
  seek: { at: number } | null;
  title: string;
  onShown: (at: number) => void;
}) {
  const [frames, setFrames] = useState<Array<{ page: string; src: string }>>([]);
  /** The page seen; the one after it is still drawing itself. */
  const [seen, setSeen] = useState<string | null>(null);
  const windows = useRef(new Map<string, HTMLIFrameElement>());
  const now = useRef(page);
  now.current = page;
  const start = useRef(from);
  start.current = from;
  const shown = useRef(onShown);
  shown.current = onShown;

  useEffect(() => {
    setFrames((all) => [...all.filter((f) => f.page === seen), { page, src: `${page}#at=${start.current.toFixed(3)}` }]);
    // `seen` alone changing starts no page.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [page]);

  function show(which: string) {
    // One that another has taken the place of is not shown any more.
    if (which !== now.current) return;
    setSeen(which);
    setFrames((all) => (all.length > 1 ? all.filter((f) => f.page === which) : all));
  }

  useEffect(() => {
    const hear = (e: MessageEvent) => {
      if (!isShows(e.data)) return;
      const of = [...windows.current].find(([, f]) => f.contentWindow === e.source)?.[0];
      if (of === undefined || of !== page) return;
      show(page);
      shown.current(e.data.at);
    };
    window.addEventListener("message", hear);
    return () => window.removeEventListener("message", hear);
  }, [page]);

  useEffect(() => {
    // Its page has no origin to name; a moment is all it is told.
    if (seek) windows.current.get(page)?.contentWindow?.postMessage({ at: seek.at }, "*");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [seek]);

  return (
    <div className="relative min-h-0 flex-1 overflow-hidden rounded-xl border border-border bg-neutral-900">
      {frames.map((f) => (
        <iframe
          key={f.page}
          ref={(el) => {
            if (el) windows.current.set(f.page, el);
            else windows.current.delete(f.page);
          }}
          src={f.src}
          // A style's page of its own may never say which moment it shows.
          onLoad={() => window.setTimeout(() => show(f.page), 1500)}
          sandbox="allow-scripts"
          title={title}
          className={cn("absolute inset-0 h-full w-full border-0", f.page !== seen && seen !== null && "opacity-0")}
        />
      ))}
    </div>
  );
}
