import assert from "node:assert/strict"
import * as data from "./price.mjs"

assert.equal(data.root, "/workspace")
assert.match(data.currency, /^[A-Z]{3}$/)
assert.ok(data.prices.tea > 0)
