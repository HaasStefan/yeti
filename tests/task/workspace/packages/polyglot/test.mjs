import assert from "node:assert/strict"
import { readFileSync } from "node:fs"

const quotes = readFileSync("packages/polyglot/quotes.csv", "utf8")
assert.equal(quotes, "subtotal,total,tax\n0,0,0\n129,139,10\n999,1079,80\n")
