import { useEffect, useMemo, useState } from "react";
import type { Config, Device } from "../types";
import type { Pair } from "../types";
import { BROWSER_TO_LINUX } from "../keymap";
import { pairColor, pairColorBg } from "../pairColors";

// ---------------------------------------------------------------------------
// Layout data
// ---------------------------------------------------------------------------

interface LayoutKey {
    name: string;
    label: string;
    w?: number;
    small?: boolean;
}

const MAIN: LayoutKey[][] = [
    [
        { name: "KEY_GRAVE", label: "`" },
        { name: "KEY_1", label: "1" },
        { name: "KEY_2", label: "2" },
        { name: "KEY_3", label: "3" },
        { name: "KEY_4", label: "4" },
        { name: "KEY_5", label: "5" },
        { name: "KEY_6", label: "6" },
        { name: "KEY_7", label: "7" },
        { name: "KEY_8", label: "8" },
        { name: "KEY_9", label: "9" },
        { name: "KEY_0", label: "0" },
        { name: "KEY_MINUS", label: "-" },
        { name: "KEY_EQUAL", label: "=" },
        { name: "KEY_BACKSPACE", label: "bksp", w: 2, small: true },
    ],
    [
        { name: "KEY_TAB", label: "tab", w: 1.5, small: true },
        { name: "KEY_Q", label: "Q" },
        { name: "KEY_W", label: "W" },
        { name: "KEY_E", label: "E" },
        { name: "KEY_R", label: "R" },
        { name: "KEY_T", label: "T" },
        { name: "KEY_Y", label: "Y" },
        { name: "KEY_U", label: "U" },
        { name: "KEY_I", label: "I" },
        { name: "KEY_O", label: "O" },
        { name: "KEY_P", label: "P" },
        { name: "KEY_LEFTBRACE", label: "[" },
        { name: "KEY_RIGHTBRACE", label: "]" },
        { name: "KEY_BACKSLASH", label: "\\", w: 1.5, small: true },
    ],
    [
        { name: "KEY_CAPSLOCK", label: "caps", w: 1.75, small: true },
        { name: "KEY_A", label: "A" },
        { name: "KEY_S", label: "S" },
        { name: "KEY_D", label: "D" },
        { name: "KEY_F", label: "F" },
        { name: "KEY_G", label: "G" },
        { name: "KEY_H", label: "H" },
        { name: "KEY_J", label: "J" },
        { name: "KEY_K", label: "K" },
        { name: "KEY_L", label: "L" },
        { name: "KEY_SEMICOLON", label: ";" },
        { name: "KEY_APOSTROPHE", label: "'" },
        { name: "KEY_ENTER", label: "enter", w: 2.25, small: true },
    ],
    [
        { name: "KEY_LEFTSHIFT", label: "shift", w: 2.25, small: true },
        { name: "KEY_Z", label: "Z" },
        { name: "KEY_X", label: "X" },
        { name: "KEY_C", label: "C" },
        { name: "KEY_V", label: "V" },
        { name: "KEY_B", label: "B" },
        { name: "KEY_N", label: "N" },
        { name: "KEY_M", label: "M" },
        { name: "KEY_COMMA", label: "," },
        { name: "KEY_DOT", label: "." },
        { name: "KEY_SLASH", label: "/" },
        { name: "KEY_RIGHTSHIFT", label: "shift", w: 2.75, small: true },
    ],
    [
        { name: "KEY_LEFTCTRL", label: "ctrl", w: 1.25, small: true },
        { name: "KEY_LEFTMETA", label: "super", w: 1.25, small: true },
        { name: "KEY_LEFTALT", label: "alt", w: 1.25, small: true },
        { name: "KEY_SPACE", label: "", w: 6.25 },
        { name: "KEY_RIGHTALT", label: "alt", w: 1.25, small: true },
        { name: "KEY_COMPOSE", label: "menu", w: 1.25, small: true },
        { name: "KEY_RIGHTCTRL", label: "ctrl", w: 1.25, small: true },
    ],
];

const NAV: (LayoutKey | null)[][] = [
    [
        { name: "KEY_INSERT", label: "ins", small: true },
        { name: "KEY_HOME", label: "home", small: true },
        { name: "KEY_PAGEUP", label: "pgup", small: true },
    ],
    [
        { name: "KEY_DELETE", label: "del", small: true },
        { name: "KEY_END", label: "end", small: true },
        { name: "KEY_PAGEDOWN", label: "pgdn", small: true },
    ],
    [null, null, null],
    [null, { name: "KEY_UP", label: "↑" }, null],
    [
        { name: "KEY_LEFT", label: "←" },
        { name: "KEY_DOWN", label: "↓" },
        { name: "KEY_RIGHT", label: "→" },
    ],
];

const NUMPAD: (LayoutKey | null)[][] = [
    [
        { name: "KEY_NUMLOCK", label: "num", small: true },
        { name: "KEY_KPSLASH", label: "/" },
        { name: "KEY_KPASTERISK", label: "*" },
        { name: "KEY_KPMINUS", label: "-" },
    ],
    [
        { name: "KEY_KP7", label: "7" },
        { name: "KEY_KP8", label: "8" },
        { name: "KEY_KP9", label: "9" },
        { name: "KEY_KPPLUS", label: "+" },
    ],
    [
        { name: "KEY_KP4", label: "4" },
        { name: "KEY_KP5", label: "5" },
        { name: "KEY_KP6", label: "6" },
        null,
    ],
    [
        { name: "KEY_KP1", label: "1" },
        { name: "KEY_KP2", label: "2" },
        { name: "KEY_KP3", label: "3" },
        { name: "KEY_KPENTER", label: "ent", small: true },
    ],
    [
        { name: "KEY_KP0", label: "0", w: 2 },
        null,
        { name: "KEY_KPDOT", label: "." },
        null,
    ],
];

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

const UNIT = 40;

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

interface Props {
    devices: Device[];
    config: Config;
    onConfigChange: (c: Config) => void;
}

type SelectionState =
    | { phase: "idle" }
    | { phase: "first"; a: string }
    | { phase: "confirm"; a: string; b: string; label: string };

// ---------------------------------------------------------------------------
// Component
// ---------------------------------------------------------------------------

export default function KeyboardLayout({
    devices,
    config,
    onConfigChange,
}: Props) {
    const [sel, setSel] = useState<SelectionState>({ phase: "idle" });
    const [pressed, setPressed] = useState<Set<string>>(new Set());
    const deviceKeys = useMemo(
        () => new Set(devices.flatMap((d) => d.keys.map((k) => k.name))),
        [devices],
    );

    // browser key event -> linux name -> highlight
    useEffect(() => {
        function down(e: KeyboardEvent) {
            if (
                e.target instanceof HTMLInputElement ||
                e.target instanceof HTMLTextAreaElement
            )
                return;
            const name = BROWSER_TO_LINUX[e.code];
            if (!name || !deviceKeys.has(name)) return;
            e.preventDefault();
            setPressed((prev) => {
                if (prev.has(name)) return prev;
                const next = new Set(prev);
                next.add(name);
                return next;
            });
        }
        function up(e: KeyboardEvent) {
            const name = BROWSER_TO_LINUX[e.code];
            if (!name) return;
            setPressed((prev) => {
                const next = new Set(prev);
                next.delete(name);
                return next;
            });
        }
        function blur() {
            setPressed(new Set());
        }
        window.addEventListener("keydown", down);
        window.addEventListener("keyup", up);
        window.addEventListener("blur", blur);
        return () => {
            window.removeEventListener("keydown", down);
            window.removeEventListener("keyup", up);
            window.removeEventListener("blur", blur);
        };
    }, [deviceKeys]);

    const pairMap = new Map<string, number>();
    config.pairs.forEach((p, i) => {
        pairMap.set(p.a, i);
        pairMap.set(p.b, i);
    });

    function handleKeyClick(name: string) {
        if (!name || !deviceKeys.has(name)) return;
        if (pairMap.has(name)) return;
        if (sel.phase === "idle") {
            setSel({ phase: "first", a: name });
        } else if (sel.phase === "first") {
            if (sel.a === name) {
                setSel({ phase: "idle" });
                return;
            }
            setSel({ phase: "confirm", a: sel.a, b: name, label: "" });
        } else {
            setSel({ phase: "idle" });
        }
    }

    function confirmPair() {
        if (sel.phase !== "confirm") return;
        const pair: Pair = { a: sel.a, b: sel.b };
        if (sel.label.trim()) pair.label = sel.label.trim();
        onConfigChange({ ...config, pairs: [...config.pairs, pair] });
        setSel({ phase: "idle" });
    }

    function keyStyle(name: string): React.CSSProperties {
        if (!name) return {};

        const isPressed = pressed.has(name);

        if (sel.phase === "first" && sel.a === name)
            return {
                borderColor: "#f59e0b",
                color: "#f59e0b",
                background: isPressed ? "#2a1e00" : "#1a1500",
            };

        if (sel.phase === "confirm") {
            if (sel.a === name)
                return {
                    borderColor: "#f59e0b",
                    color: "#f59e0b",
                    background: isPressed ? "#2a1e00" : "#1a1500",
                };
            if (sel.b === name)
                return {
                    borderColor: "#60a5fa",
                    color: "#60a5fa",
                    background: isPressed ? "#001a2a" : "#00101a",
                };
        }

        const pairIdx = pairMap.get(name);
        if (pairIdx !== undefined) {
            const c = pairColor(pairIdx, config.pairs.length);
            if (isPressed)
                return {
                    borderColor: c,
                    color: c,
                    background: pairColorBg(pairIdx, config.pairs.length),
                };
            return { borderColor: c, color: c };
        }

        if (!deviceKeys.has(name)) return { opacity: 0.15, cursor: "default" };

        if (isPressed)
            return {
                background: "#2a2a2a",
                borderColor: "#555",
                color: "#fff",
            };

        return {};
    }

    function renderKey(key: LayoutKey, idx: number) {
        const w = (key.w ?? 1) * UNIT - 4;
        if (!key.name)
            return <div key={idx} style={{ width: w, flexShrink: 0 }} />;
        const clickable = deviceKeys.has(key.name) && !pairMap.has(key.name);
        return (
            <div
                key={idx}
                className={`key${clickable ? " clickable" : ""}${key.small ? " small" : ""}`}
                style={{ width: w, flexShrink: 0, ...keyStyle(key.name) }}
                onClick={() => handleKeyClick(key.name)}
                title={key.name}
            >
                {key.label}
            </div>
        );
    }

    function renderOptKey(key: LayoutKey | null, idx: number) {
        if (!key)
            return <div key={idx} style={{ width: UNIT - 4, flexShrink: 0 }} />;
        return renderKey(key, idx);
    }

    return (
        <div className="keyboard-wrap">
            <div className="device-name">
                {devices.length > 0 ? devices[0].name : "no keyboard detected"}
            </div>

            <div className="keyboard-body">
                {/* main block */}
                <div className="key-rows">
                    {MAIN.map((row, ri) => (
                        <div key={ri} className="key-row">
                            {row.map((key, ki) => renderKey(key, ki))}
                        </div>
                    ))}
                </div>

                <div className="kbd-gap" />

                {/* nav + arrows */}
                <div className="key-rows">
                    {NAV.map((row, ri) => (
                        <div key={ri} className="key-row">
                            {row.map((key, ki) => renderOptKey(key, ki))}
                        </div>
                    ))}
                </div>

                <div className="kbd-gap" />

                {/* numpad */}
                <div className="key-rows">
                    {NUMPAD.map((row, ri) => (
                        <div key={ri} className="key-row">
                            {row.map((key, ki) => renderOptKey(key, ki))}
                        </div>
                    ))}
                </div>
            </div>

            {/* selection hint */}
            <div className="kbd-hint">
                {sel.phase === "idle" && (
                    <span className="dim">click two keys to create a pair</span>
                )}
                {sel.phase === "first" && (
                    <span className="amber">
                        select second key - or click same key to cancel
                    </span>
                )}
                {sel.phase === "confirm" && (
                    <span className="confirm-row">
                        <span className="amber">{sel.a}</span>
                        <span className="dim"> + </span>
                        <span className="blue">{sel.b}</span>
                        <input
                            className="label-input"
                            placeholder="label (optional)"
                            value={sel.label}
                            onChange={(e) =>
                                setSel({ ...sel, label: e.target.value })
                            }
                            onKeyDown={(e) => {
                                if (e.key === "Enter") {
                                    e.stopPropagation();
                                    confirmPair();
                                }
                                if (e.key === "Escape") {
                                    e.stopPropagation();
                                    setSel({ phase: "idle" });
                                }
                            }}
                            autoFocus
                        />
                        <button onClick={confirmPair}>add</button>
                        <button onClick={() => setSel({ phase: "idle" })}>
                            cancel
                        </button>
                    </span>
                )}
            </div>
        </div>
    );
}
