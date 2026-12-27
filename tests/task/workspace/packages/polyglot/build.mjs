import { execFileSync } from "node:child_process"
import { closeSync, openSync, writeFileSync } from "node:fs"

const quotes = openSync("packages/polyglot/quotes.csv", "w")
try {
  writeFileSync(quotes, "subtotal,total,tax\n")
  execFileSync("packages/polyglot/checkout", ["0", "129", "999"], { stdio: [0, quotes, 2] })
} finally {
  closeSync(quotes)
}
