import assert from "node:assert/strict"
import { ProductCard } from "./dist/product-card.js"

assert.deepEqual(ProductCard.ɵcmp.selectors, [["market-product"]])
assert.equal(typeof ProductCard.ɵcmp.template, "function")
assert.equal(ProductCard.ɵfac().title, "Tea")
