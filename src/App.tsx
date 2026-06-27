import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { ensureNotificationPermission, notify } from "./notifications";
import "./App.css";

interface TickPayload {
  remaining: number;
  is_running: boolean;
  is_paused: boolean;
}

const PRESETS = [
  { label: "25 min", seconds: 1500 },
  { label: "45 min", seconds: 2700 },
  { label: "60 min", seconds: 3600 },
];

function formatTime(seconds: number): string {
  const m = Math.floor(seconds / 60);
  const s = seconds % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

function parseTime(raw: string): number | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const parts = trimmed.split(":");
  let mins: number;
  let secs = 0;
  if (parts.length === 2) {
    mins = parseInt(parts[0], 10);
    secs = parseInt(parts[1], 10);
  } else if (parts.length === 1) {
    mins = parseInt(parts[0], 10);
  } else {
    return null;
  }
  if (isNaN(mins) || isNaN(secs) || mins < 0 || secs < 0 || secs > 59) return null;
  return Math.max(1, mins * 60 + secs);
}

function App() {
  const [remaining, setRemaining] = useState(1500);
  const [duration, setDuration] = useState(1500);
  const [isRunning, setIsRunning] = useState(false);
  const [isPaused, setIsPaused] = useState(false);
  const [permissionGranted, setPermissionGranted] = useState<boolean | null>(null);
  const [editValue, setEditValue] = useState<string | null>(null);
  const unlistenTick = useRef<UnlistenFn | null>(null);
  const unlistenFinished = useRef<UnlistenFn | null>(null);

  // Initialer State vom Backend holen
  async function loadState() {
    const state = await invoke<{
      duration: number;
      remaining: number;
      is_running: boolean;
      is_paused: boolean;
    }>("get_timer_state");
    setDuration(state.duration);
    setRemaining(state.remaining);
    setIsRunning(state.is_running);
    setIsPaused(state.is_paused);
  }

  useEffect(() => {
    // Berechtigung anfordern
    ensureNotificationPermission().then(setPermissionGranted);
    // Backend-State laden
    loadState();

    // Auf Ticks hören
    listen<TickPayload>("timer-tick", (event) => {
      const p = event.payload;
      setRemaining(p.remaining);
      setIsRunning(p.is_running);
      setIsPaused(p.is_paused);
    }).then((un) => (unlistenTick.current = un));

    // Auf Timer-Ende hören -> Benachrichtigung
    listen("timer-finished", () => {
      notify("Zeit aufstehen!", "Tritt auf der Stelle oder mach eine kurze Pause.");
    }).then((un) => (unlistenFinished.current = un));

    return () => {
      unlistenTick.current?.();
      unlistenFinished.current?.();
    };
  }, []);

  async function startTimer(seconds: number) {
    setDuration(seconds);
    setEditValue(null);
    await invoke("start_background_timer", { duration: seconds });
  }

  async function pauseTimer() {
    await invoke("pause_timer");
    setIsPaused(true);
  }

  async function resumeTimer() {
    await invoke("resume_timer");
    setIsPaused(false);
  }

  async function stopTimer() {
    await invoke("stop_timer");
    setRemaining(duration);
    setIsRunning(false);
    setIsPaused(false);
  }

  function commitEdit(raw: string) {
    const secs = parseTime(raw);
    setEditValue(null);
    if (secs === null) return;
    setDuration(secs);
    if (!isRunning) setRemaining(secs);
  }

  const progress = duration > 0
    ? Math.min(100, Math.max(0, ((duration - remaining) / duration) * 100))
    : 0;
  const radius = 110;
  const circumference = 2 * Math.PI * radius;
  const dashOffset = circumference * (1 - progress / 100);

  return (
    <main className="container">
      <h1 className="title">move-it</h1>

      {permissionGranted === false && (
        <p className="warning">Benachrichtigungen sind deaktiviert.</p>
      )}

      <div className="ring-wrapper">
        <svg className="ring" viewBox="0 0 250 250">
          <circle
            className="ring-bg"
            cx="125"
            cy="125"
            r={radius}
            fill="none"
            strokeWidth="12"
          />
          <circle
            className="ring-fg"
            cx="125"
            cy="125"
            r={radius}
            fill="none"
            strokeWidth="12"
            strokeDasharray={circumference}
            strokeDashoffset={dashOffset}
            transform="rotate(-90 125 125)"
          />
        </svg>
        <div className="ring-text">
          <input
            className="time"
            value={editValue !== null ? editValue : formatTime(remaining)}
            readOnly={isRunning || isPaused}
            onChange={(e) => setEditValue(e.target.value)}
            onFocus={() => {
              if (!isRunning && !isPaused) {
                setEditValue(formatTime(remaining));
              }
            }}
            onBlur={() => {
              if (editValue !== null) {
                commitEdit(editValue);
              }
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                (e.target as HTMLInputElement).blur();
              } else if (e.key === "Escape") {
                setEditValue(null);
                (e.target as HTMLInputElement).blur();
              }
            }}
          />
          <span className="state">
            {!isRunning ? "Bereit" : isPaused ? "Pausiert" : "Läuft"}
          </span>
        </div>
      </div>

      <div className="controls">
        {!isRunning ? (
          <button className="btn btn-primary" onClick={() => startTimer(duration)}>
            Start
          </button>
        ) : isPaused ? (
          <button className="btn btn-primary" onClick={resumeTimer}>
            Weiter
          </button>
        ) : (
          <button className="btn btn-primary" onClick={pauseTimer}>
            Pause
          </button>
        )}
        <button className="btn btn-ghost" onClick={stopTimer} disabled={!isRunning}>
          Stopp
        </button>
      </div>

      <div className="presets">
        {PRESETS.map((p) => (
          <button
            key={p.seconds}
            className={`chip ${p.seconds === duration ? "chip-active" : ""}`}
            onClick={() => {
              setDuration(p.seconds);
              if (!isRunning) setRemaining(p.seconds);
            }}
            disabled={isRunning}
          >
            {p.label}
          </button>
        ))}
      </div>
    </main>
  );
}

export default App;