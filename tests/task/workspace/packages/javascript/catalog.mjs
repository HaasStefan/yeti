import { existsSync, readdirSync, readFileSync } from "node:fs"

const catalog = {}
const discount = existsSync("discount.json") ? JSON.parse(readFileSync("discount.json")) : 0
for (const name of readdirSync("items").sort()) {
  catalog[name.slice(0, -5)] = JSON.parse(readFileSync(`items/${name}`)) - discount
}
process.stdout.write(`export const prices = ${JSON.stringify(catalog)}\n`)
