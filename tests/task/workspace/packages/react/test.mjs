import assert from "node:assert/strict"
import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"
import { Receipt } from "./dist/receipt.js"

const receipt = createElement(Receipt, { item: "Tea & milk", cents: 125 })
assert.equal(renderToStaticMarkup(receipt), "<p>Tea &amp; milk: 1.25</p>")
