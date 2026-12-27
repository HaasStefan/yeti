import { execFileSync } from "node:child_process"
import { closeSync, openSync, writeFileSync } from "node:fs"

const output = openSync("packages/javascript/price.mjs", "w")
try {
  writeFileSync(output, `export const root = ${JSON.stringify(process.env.PWD)}\n`)
  writeFileSync(output, `export const currency = ${JSON.stringify(process.env.CURRENCY ?? "EUR")}\n`)
  execFileSync("node", ["catalog.mjs"], { cwd: "packages/javascript", stdio: [0, output, 2] })
} finally {
  closeSync(output)
}
