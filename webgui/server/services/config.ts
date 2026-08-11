import type { Config } from "../../src/types";
import { chmod, mkdir, rename, unlink, writeFile } from "node:fs/promises";
import { KEY_MAP } from "./keyboard";

const CONFIG_PATH = process.env.SNAPTAP_CONFIG ?? "/etc/snaptap/config.json";

const DEFAULT_CONFIG: Config = {
    pairs: [
        { a: "KEY_A", b: "KEY_D", label: "Strafe" },
        { a: "KEY_W", b: "KEY_S", label: "Move" },
        { a: "KEY_LEFT", b: "KEY_RIGHT", label: "Arrow H" },
        { a: "KEY_UP", b: "KEY_DOWN", label: "Arrow V" },
    ],
};

const VALID_KEYS = new Set(Object.values(KEY_MAP).map(([name]) => name));

export function validateConfig(value: unknown): Config {
    if (!value || typeof value !== "object" || !("pairs" in value)) {
        throw new Error("config must contain a pairs array");
    }
    const pairs = (value as { pairs?: unknown }).pairs;
    if (!Array.isArray(pairs) || pairs.length < 1 || pairs.length > 32) {
        throw new Error("pairs must contain between 1 and 32 entries");
    }

    const used = new Set<string>();
    const normalized = pairs.map((item, index) => {
        if (!item || typeof item !== "object") {
            throw new Error(`pair ${index + 1} must be an object`);
        }
        const { a, b, label } = item as Record<string, unknown>;
        if (
            typeof a !== "string" ||
            !VALID_KEYS.has(a) ||
            typeof b !== "string" ||
            !VALID_KEYS.has(b)
        ) {
            throw new Error(`pair ${index + 1} contains an unsupported key`);
        }
        if (a === b) throw new Error(`pair ${index + 1} uses the same key twice`);
        if (used.has(a) || used.has(b)) {
            throw new Error(`pair ${index + 1} reuses a key from another pair`);
        }
        if (
            label !== undefined &&
            (typeof label !== "string" || label.length > 80)
        ) {
            throw new Error(`pair ${index + 1} has an invalid label`);
        }
        used.add(a);
        used.add(b);
        const normalizedLabel = typeof label === "string" ? label.trim() : undefined;
        return normalizedLabel ? { a, b, label: normalizedLabel } : { a, b };
    });
    return { pairs: normalized };
}

export async function readConfig(): Promise<Config> {
    try {
        const text = await Bun.file(CONFIG_PATH).text();
        return validateConfig(JSON.parse(text));
    } catch {
        return DEFAULT_CONFIG;
    }
}

async function sudo(args: string[], input?: string): Promise<void> {
    const proc = Bun.spawn(["sudo", "-n", ...args], {
        stdin: input === undefined ? "ignore" : "pipe",
        stdout: "ignore",
        stderr: "pipe",
    });
    if (input !== undefined) {
        proc.stdin.write(input);
        proc.stdin.end();
    }
    await proc.exited;
    if (proc.exitCode !== 0) {
        const err = (await new Response(proc.stderr).text()).trim();
        throw new Error(err || `sudo ${args[0]} failed`);
    }
}

export async function writeConfig(config: Config): Promise<void> {
    const valid = validateConfig(config);
    const json = JSON.stringify(valid, null, 2) + "\n";
    const separator = CONFIG_PATH.lastIndexOf("/");
    const directory = separator > 0 ? CONFIG_PATH.slice(0, separator) : ".";
    const temporary = `${CONFIG_PATH}.tmp-${process.pid}-${crypto.randomUUID()}`;

    // Development and root-run services can write without sudo.
    try {
        await mkdir(directory, { recursive: true, mode: 0o755 });
        await writeFile(temporary, json, { flag: "wx", mode: 0o644 });
        await chmod(temporary, 0o644);
        await rename(temporary, CONFIG_PATH);
        return;
    } catch (error) {
        await unlink(temporary).catch(() => {});
        const code = (error as NodeJS.ErrnoException).code;
        if (code !== "EACCES" && code !== "EPERM" && code !== "EROFS") {
            throw error;
        }
    }

    // -n fails immediately instead of hanging when the service has no sudo
    // permission. Rename keeps readers from seeing a partially written file.
    await sudo(["install", "-d", "-m", "0755", directory]);
    try {
        await sudo(["tee", temporary], json);
        await sudo(["chmod", "0644", temporary]);
        await sudo(["mv", temporary, CONFIG_PATH]);
    } catch (error) {
        await sudo(["rm", "-f", temporary]).catch(() => {});
        throw error;
    }
}
