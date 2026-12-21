import { returnedImages, ToolImage } from "./tool-image";
import { toolDisplay } from "./tool-presentation";
import { createMemo, For, Show } from "solid-js";
import { toolMetadata } from "../engine/parts";
import { scriptSource } from "./tool-labels";
import { Markdown } from "./markdown";

import type { ToolPart } from "../engine/parts";

const maxOutputChars = 20_000;

/** An `exec` or `wait` call: the script, highlighted, then what it has put out so far or in the end. */
export function ScriptBody(props: { part: ToolPart }) {
    const state = () => toolDisplay(props.part);
    const source = () => scriptSource(props.part);
    const output = () => {
        const current = state();
        if (current.status === "completed") return current.output;
        if (current.status === "error") return "";

        const running = toolMetadata(props.part).output;
        return typeof running === "string" ? running : "";
    };
    const images = createMemo(() => returnedImages(props.part));

    return (
        <Show when={source() || output() || images().length > 0}>
            <div class="tool-card space-y-2 text-[length:calc(0.85rem*var(--ui-text-scale,1))]">
                <Show when={source()}>
                    {(code) => (
                        <div class="max-h-80 overflow-auto">
                            <Markdown text={"```js\n" + code() + "\n```"} done />
                        </div>
                    )}
                </Show>
                <Show when={output()}>
                    {(text) => (
                        <div class="transcript-tool-output max-h-80 overflow-auto font-mono text-xs break-words whitespace-pre-wrap text-ink-muted">
                            {text().length > maxOutputChars ? text().slice(0, maxOutputChars) + "\n..." : text()}
                        </div>
                    )}
                </Show>
                <Show when={images().length > 0}>
                    <div class="flex flex-wrap gap-2">
                        <For each={images()}>{(hash) => <ToolImage hash={hash} />}</For>
                    </div>
                </Show>
            </div>
        </Show>
    );
}
