import { useState } from "react";
import { ChevronDown, Download, FileDown, FileText, FolderOpen, Palette, PlayCircle } from "lucide-react";
import type { StudioClient } from "../api/client";
import { notifySuccess } from "../lib/notify";
import { Spinner } from "./ui/activity";
import { Button } from "./ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "./ui/dropdown-menu";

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

/** A run's report, opened in this machine's browser, with PDF, folder, and CI files tucked under Export. */
export function RunResults({ client, run, fail }: { client: StudioClient; run: string; fail: (e: unknown) => void }) {
  const [printing, setPrinting] = useState(false);
  const show = (path: string) => client.show(run, path).catch(fail);
  const printPdf = async () => {
    setPrinting(true);
    try {
      const file = await client.reportPdf(run);
      await show(file);
      notifySuccess(`Opened ${file}`);
    } catch (e) {
      fail(e);
    } finally {
      setPrinting(false);
    }
  };
  return (
    <div className="flex shrink-0 items-center gap-1.5">
      <Button
        size="xs"
        variant="outline"
        onClick={() => show("report.html")}
        title="report.html, in this machine's browser"
      >
        <FileText className="h-3 w-3" /> Report
      </Button>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button size="xs" variant="outline" disabled={printing} title="PDF, run folder, and CI files">
            {printing ? <Spinner className="h-3 w-3" /> : <Download className="h-3 w-3" />} {printing ? "Printing…" : "Export"}{" "}
            <ChevronDown className="h-3 w-3 opacity-60" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="w-44">
          <DropdownMenuItem onSelect={() => void printPdf()} title="The report printed to report.pdf in Chrome or Edge, beside it, and opened">
            <FileDown className="h-3.5 w-3.5" /> Save as PDF
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => show("")} title="The run's folder: pictures, videos, logs">
            <FolderOpen className="h-3.5 w-3.5" /> Open folder
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuItem onSelect={() => void download(client, run, "junit.xml").catch(fail)} title="For any CI's test results">
            <Download className="h-3.5 w-3.5" /> junit.xml
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => void download(client, run, "run.json").catch(fail)} title="The whole run, as data">
            <Download className="h-3.5 w-3.5" /> run.json
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}

/** The guides a run wrote, each opened in this machine's own app for it. */
export function GuideLinks({
  client,
  guides,
  fail,
  onLook,
}: {
  client: StudioClient;
  guides: string[];
  fail: (e: unknown) => void;
  /** Goes to where a video's look is chosen, given its guide's folder. */
  onLook?: (guide: string) => void;
}) {
  if (guides.length === 0) return null;
  return (
    <div className="space-y-0.5">
      {guides.map((g) => (
        <div key={g} className="flex items-center gap-2">
          <Button size="xs" variant="outline" onClick={() => client.show(null, g).catch(fail)} title={`guides/${g}`}>
            {g.endsWith(".mp4") ? <PlayCircle className="h-3 w-3" /> : <FileText className="h-3 w-3" />} Open
          </Button>
          {onLook && g.endsWith("/guide.mp4") && (
            <Button size="xs" variant="outline" onClick={() => onLook(g.slice(0, -"/guide.mp4".length))} title="Choose its colours, captions and the rest, without running the flow again">
              <Palette className="h-3 w-3" /> Change its look
            </Button>
          )}
          <span className="truncate font-mono">guides/{g}</span>
        </div>
      ))}
    </div>
  );
}
