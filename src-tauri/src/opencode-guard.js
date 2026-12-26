// Secret Guard for opencode, put here by SiteGoose Terminal (Connect in the tab menu; Disconnect removes it).
// Passes opencode's tool calls to sitegoose-key. Does nothing outside SiteGoose Terminal.
import { spawnSync } from "node:child_process"
import { existsSync } from "node:fs"

const HELPER = "@HELPER@"
const WSL = "@WSL@"

function ask(event) {
  let input = JSON.stringify(event)
  // in WSL the helper is a Windows program: send it this distro's env variables first
  if (WSL) input = Object.entries(process.env).map(([k, v]) => `${k}=${v}`).join("\0") + "\0\0" + input
  const args = ["--guard", "opencode", ...(WSL ? ["--wsl", WSL] : [])]
  const p = spawnSync(HELPER, args, { input, encoding: "utf8", timeout: 15000, maxBuffer: 1 << 28, windowsHide: true })
  try {
    return JSON.parse(p.stdout)
  } catch {
    return {}
  }
}

export const SiteGooseSecretGuardApp = async ({ directory }) => {
  if (!process.env.SITEGOOSE_TAB_ID || !process.env.SITEGOOSE_TAB_DIR || !existsSync(HELPER)) return {}
  const notes = new Map() // what to say with a command's output
  return {
    "tool.execute.before": async (input, output) => {
      const said = ask({ hook_event_name: "PreToolUse", tool_name: input.tool, tool_input: output.args, cwd: directory })
      const why = said.hookSpecificOutput?.permissionDecisionReason
      if (why) throw new Error(why)
      if (said.systemMessage) notes.set(input.callID, said.systemMessage)
    },
    "tool.execute.after": async (input, output) => {
      if (typeof output?.output !== "string") return
      const said = ask({ hook_event_name: "PostToolUse", tool_name: input.tool, tool_response: output.output, cwd: directory })
      if (said.reason) output.output = said.reason
      if (notes.has(input.callID)) output.output += `\n\n${notes.get(input.callID)}`
      notes.delete(input.callID)
    },
    "shell.env": async (_input, output) => {
      for (const name of ask({ hook_event_name: "SessionStart", cwd: directory }).hide ?? []) output.env[name] = ""
    },
    "chat.message": async (_input, output) => {
      const texts = output.parts.filter((p) => p.type === "text")
      const said = ask({ hook_event_name: "UserPromptSubmit", prompt: texts.map((p) => p.text).join("\0"), cwd: directory })
      if (said.prompt) said.prompt.split("\0").forEach((text, i) => (texts[i].text = text))
    },
  }
}
