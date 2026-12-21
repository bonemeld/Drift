// Installs exec's globals around the host functions, which stay out of the script's reach; returns what the cell's loop calls.
(host, catalog) => {
    "use strict";
    const pending = new Map();
    const timers = new Map();

    const stringify = (value) => {
        if (typeof value === "string") return value;
        try {
            const json = JSON.stringify(value);
            if (json !== undefined) return json;
        } catch {}
        return String(value);
    };

    const describe = (error) => {
        if (!(error instanceof Error)) return stringify(error);
        const stack = typeof error.stack === "string" ? error.stack.trimEnd() : "";
        return stack ? `${error}\n${stack}` : String(error);
    };

    const call = (tool, bare) => (input) =>
        new Promise((resolve, reject) => {
            const args = typeof input === "string" && bare !== null ? { [bare]: input } : (input ?? {});
            pending.set(host.call(tool, JSON.stringify(args)), { resolve, reject });
        });

    const image = (item) => {
        const url =
            typeof item === "string"
                ? item
                : item?.type === "image"
                  ? `data:${item.mimeType};base64,${item.data}`
                  : item?.image_url;
        const parts = typeof url === "string" ? /^data:([^;,]+);base64,([\s\S]+)$/.exec(url) : null;
        if (!parts) {
            throw new TypeError("image() takes a base64 data: URL, { image_url }, or an ImageContent block");
        }
        host.image(parts[1], parts[2]);
    };

    const tools = {};
    for (const entry of catalog) tools[entry.name] = call(entry.tool, entry.bare);

    const globals = {
        tools: Object.freeze(tools),
        ALL_TOOLS: Object.freeze(catalog.map(({ name, description }) => Object.freeze({ name, description }))),
        text: (value) => host.text(stringify(value)),
        image,
        generatedImage: (result) => {
            image(result?.image_url);
            if (result?.output_hint) host.text(stringify(result.output_hint));
        },
        store: (key, value) => host.store(String(key), JSON.stringify(value) ?? "null"),
        load: (key) => {
            const json = host.load(String(key));
            return json === undefined ? undefined : JSON.parse(json);
        },
        notify: (value) => host.notify(stringify(value)),
        yield_control: () => host.yield(),
        exit: () => {
            host.exit();
            throw new Error("exit");
        },
        setTimeout: (callback, delayMs) => {
            const id = host.timer(Math.max(0, Number(delayMs) || 0));
            timers.set(id, callback);
            return id;
        },
        clearTimeout: (id) => {
            if (timers.delete(id)) host.clear(id);
        },
    };
    for (const [name, value] of Object.entries(globals)) {
        Object.defineProperty(globalThis, name, { value, writable: false, enumerable: false, configurable: false });
    }
    delete globalThis.console;

    return {
        settle: (id, ok, text) => {
            const waiter = pending.get(id);
            pending.delete(id);
            if (waiter) ok ? waiter.resolve(text) : waiter.reject(new Error(text));
        },
        fire: (id) => {
            const callback = timers.get(id);
            timers.delete(id);
            if (typeof callback === "function") callback();
        },
        describe,
    };
};
