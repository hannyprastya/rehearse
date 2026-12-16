import { useCallback, useEffect, useState } from "react";
import { Play, RefreshCw, Undo2 } from "lucide-react";
import type { Devices, StartOptions } from "../api/types";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import { Spinner } from "./ui/activity";
import { Button } from "./ui/button";
import { Card, CardHeader, CardTitle } from "./ui/card";
import { Checkbox } from "./ui/checkbox";
import { Label } from "./ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./ui/select";

/** Where the start choices are kept: read-only, the default, keeps the emulator's image as it was. */
const KEPT_START = "rehearse.studio.emulatorStart";

function readStart(text: string | null): StartOptions {
  try {
    const o = JSON.parse(text ?? "") as Record<string, unknown>;
    return { readOnly: o.readOnly !== false, headless: o.headless === true, create: o.create === true };
  } catch {
    return { readOnly: true, headless: false, create: false };
  }
}

/** The devices flows can run on, an Android emulator started, and what killed runs left put back: `rehearse devices`. */
export function DevicesCard({ studio }: { studio: Studio }) {
  const { client, fail } = studio;
  const [devices, setDevices] = useState<Devices | null>(null);
  const [emulator, setEmulator] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  const [how, setHow] = useState<StartOptions>(() => readStart(localStorage.getItem(KEPT_START)));
  const choose = (change: StartOptions) => {
    const next = { ...how, ...change };
    localStorage.setItem(KEPT_START, JSON.stringify(next));
    setHow(next);
  };
  const start = (name: string | undefined, also: StartOptions = {}) =>
    doing("start", async () => `Started ${await client.startDevice(name, { ...how, ...also })}.`);

  const read = useCallback(() => {
    setRefreshing(true);
    client
      .devices()
      .then((d) => {
        setDevices(d);
        setEmulator((e) => (e && d.emulators.includes(e) ? e : (d.emulators[0] ?? "")));
      }, fail)
      .finally(() => setRefreshing(false));
  }, [client, fail]);
  useEffect(read, [read]);

  const doing = async (what: string, work: () => Promise<string>) => {
    setBusy(what);
    setSaid(null);
    try {
      setSaid(await work());
    } catch (e) {
      fail(e);
    } finally {
      setBusy(null);
      read();
    }
  };

  return (
    <Card className="shrink-0">
      <CardHeader className="shrink-0">
        <CardTitle>Devices</CardTitle>
        <Button size="icon" variant="ghost" onClick={read} disabled={refreshing} title="Look again" aria-label="Look again">
          <RefreshCw className={cn("h-3.5 w-3.5", refreshing && "animate-spin")} />
        </Button>
      </CardHeader>
      <div className="space-y-2 p-3 text-xs">
        {devices === null ? (
          <div className="flex items-center gap-2 text-muted-foreground">
            <Spinner className="h-3.5 w-3.5 text-indigo-500" /> Looking for devices…
          </div>
        ) : (
          <>
            <div className="space-y-0.5 font-mono">
              {devices.attached.map((d) => (
                <div key={d}>{d}</div>
              ))}
            </div>
            {(devices.emulators.length > 0 || !devices.problem) && (
              <div className="flex flex-wrap gap-x-3 gap-y-1">
                <Label
                  className="flex cursor-pointer items-center gap-1.5 font-normal"
                  title="Keep nothing: the emulator's image is not changed, and several copies can run side by side"
                >
                  <Checkbox checked={how.readOnly ?? true} onCheckedChange={(c) => choose({ readOnly: c === true })} />
                  Read-only
                </Label>
                <Label className="flex cursor-pointer items-center gap-1.5 font-normal" title="Start it with no window">
                  <Checkbox checked={how.headless ?? false} onCheckedChange={(c) => choose({ headless: c === true })} />
                  No window
                </Label>
                <Label
                  className="flex cursor-pointer items-center gap-1.5 font-normal"
                  title="Where there is none, make one from the newest system image installed: nothing is downloaded"
                >
                  <Checkbox checked={how.create ?? false} onCheckedChange={(c) => choose({ create: c === true })} />
                  Make one if none
                </Label>
              </div>
            )}
            {devices.emulators.length > 0 ? (
              <div className="flex items-center gap-2">
                <Select value={emulator} onValueChange={setEmulator}>
                  <SelectTrigger className="h-7 min-w-0 flex-1" aria-label="Emulator">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {devices.emulators.map((e) => (
                      <SelectItem key={e} value={e}>
                        {e}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
                <Button
                  size="sm"
                  variant="outline"
                  disabled={busy !== null}
                  title="Boots it and waits until Android has started: rehearse devices start"
                  onClick={() => start(emulator)}
                >
                  {busy === "start" ? <Spinner className="h-3 w-3" /> : <Play className="h-3 w-3" />}{" "}
                  {busy === "start" ? "Starting… (a minute or two)" : "Start"}
                </Button>
              </div>
            ) : devices.problem ? (
              <div className="text-muted-foreground">No emulator to start: {devices.problem}</div>
            ) : (
              <div className="flex items-center gap-2 text-muted-foreground">
                No emulator yet.
                <Button
                  size="sm"
                  variant="outline"
                  disabled={busy !== null}
                  title="Makes one from the newest system image installed and boots it: rehearse devices start --create"
                  onClick={() => start(undefined, { create: true })}
                >
                  {busy === "start" ? <Spinner className="h-3 w-3" /> : <Play className="h-3 w-3" />} Make one and start it
                </Button>
              </div>
            )}
            {devices.left.map((l) => (
              <div key={l} className="text-amber-700 dark:text-amber-300">
                {l}
              </div>
            ))}
            <Button
              size="xs"
              variant="ghost"
              disabled={busy !== null}
              title="Puts back what runs that were killed left on devices: rehearse devices restore"
              onClick={() =>
                doing(
                  "restore",
                  async () => (await client.restoreDevices()).join("\n") || "Nothing was left to put back.",
                )
              }
            >
              {busy === "restore" ? <Spinner className="h-3 w-3" /> : <Undo2 className="h-3 w-3" />}{" "}
              {busy === "restore" ? "Restoring…" : "Put back what killed runs left"}
            </Button>
            {said && <div className="whitespace-pre-wrap text-muted-foreground">{said}</div>}
          </>
        )}
      </div>
    </Card>
  );
}
