import { useState } from "react";
import { Download, FileDown, FileText, FolderOpen, PlayCircle } from "lucide-react";
import type { StudioClient } from "../api/client";
import { Button } from "./ui/button";

/** Saves a file a run wrote, as the browser saves a download. */
async function download(client: StudioClient, run: string, path: string) {
  const blob = await client.runFile(run, path);
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = `${run.replaceAll("/", "_")}-${path}`;
  a.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** A run's report, opened in this machine's browser or printed, its folder, and its files for CI. */
export function RunResults({ client, run, fail }: { client: StudioClient; run: string; fail: (e: unknown) => void }) {
  const [printing, setPrinting] = useState(false);
  const show = (path: string) => client.show(run, path).catch(fail);
  return (
    <div className="flex flex-wrap items-center gap-1.5">
      <Button
        size="xs"
        variant="outline"
        onClick={() => show("report.html")}
        title="report.html, in this machine's browser"
      >
        <FileText className="h-3 w-3" /> Report
      </Button>
      <Button
        size="xs"
        variant="outline"
        disabled={printing}
        title="The report printed to report.pdf in Chrome or Edge, beside it, and opened"
        onClick={async () => {
          setPrinting(true);
          try {
            await show(await client.reportPdf(run));
          } catch (e) {
            fail(e);
          } finally {
            setPrinting(false);
          }
        }}
      >
        <FileDown className="h-3 w-3" /> {printing ? "Printing…" : "PDF"}
      </Button>
      <Button size="xs" variant="ghost" onClick={() => show("")} title="The run's folder: pictures, videos, logs">
        <FolderOpen className="h-3 w-3" /> Folder
      </Button>
      {(["junit.xml", "run.json"] as const).map((f) => (
        <Button
          key={f}
          size="xs"
          variant="ghost"
          title={f === "junit.xml" ? "For any CI's test results" : "The whole run, as data"}
          onClick={() => download(client, run, f).catch(fail)}
        >
          <Download className="h-3 w-3" /> {f}
        </Button>
      ))}
    </div>
  );
}

/** The guides a run wrote, each opened in this machine's own app for it. */
export function GuideLinks({
  client,
  guides,
  fail,
}: {
  client: StudioClient;
  guides: string[];
  fail: (e: unknown) => void;
}) {
  if (guides.length === 0) return null;
  return (
    <div className="space-y-0.5">
      {guides.map((g) => (
        <div key={g} className="flex items-center gap-2">
          <Button size="xs" variant="outline" onClick={() => client.show(null, g).catch(fail)} title={`guides/${g}`}>
            {g.endsWith(".mp4") ? <PlayCircle className="h-3 w-3" /> : <FileText className="h-3 w-3" />} Open
          </Button>
          <span className="truncate font-mono">guides/{g}</span>
        </div>
      ))}
    </div>
  );
}
