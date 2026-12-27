import assert from "node:assert/strict"
import { total } from "./dist/cart.js"

assert.equal(total([]), 0)
assert.equal(total([{ cents: 120, quantity: 2 }, { cents: 55, quantity: 3 }]), 405)
