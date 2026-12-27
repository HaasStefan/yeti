import assert from "node:assert/strict"
import { execFileSync, spawnSync } from "node:child_process"
import { createHash, randomUUID } from "node:crypto"
import {
  cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync
} from "node:fs"
import { basename, join, resolve } from "node:path"
import { stripVTControlCharacters } from "node:util"
import graph from "./workspace/.yeti/tasks.ts"

const fixture = join(import.meta.dirname, "workspace")
const scratch = resolve(`.task_07-${randomUUID()}`)
const nativeOnly = process.argv[2] === "--native"
const price = "packages/javascript/price.mjs"
const tea = "packages/javascript/items/tea.json"
const catalog = "packages/javascript/catalog.mjs"
const cart = "packages/typescript/cart.ts"
const cartDist = "packages/typescript/dist"
const outputs = [
  price, cartDist, "packages/angular/dist", "packages/react/dist",
  "packages/polyglot/checkout", "packages/polyglot/quotes.csv"
]
const tasks = graph.tasks.map(task => task.id)
const prices = ["prices:build", "prices:test"]
const carts = ["cart:build", "cart:test"]
const remove = path => rmSync(path, { recursive: true, force: true })
const read = (root, path) => readFileSync(join(root, path), "utf8")
const write = (root, path, text) => writeFileSync(join(root, path), text)

function populate(root) {
  const skip = new Set([".bin", ".modules.yaml", ".pnpm", ".pnpm-workspace-state-v1.json"])
  for (const name of readdirSync(fixture)) {
    cpSync(join(fixture, name), join(root, name), {
      recursive: true,
      force: false,
      errorOnExist: true,
      filter: path => !skip.has(basename(path)) && !outputs.includes(path.slice(fixture.length + 1))
    })
  }
  execFileSync("chmod", ["-R", "u+w", ...readdirSync(fixture)], { cwd: root })
}

function clean(root, paths = outputs) {
  for (const path of paths) remove(join(root, path))
}

function digest(root) {
  const result = {}
  function visit(path) {
    const file = join(root, path)
    const info = statSync(file)
    if (info.isDirectory()) {
      result[path] = [info.mode & 0o777]
      for (const entry of readdirSync(file)) visit(join(path, entry))
    } else {
      result[path] = [info.mode & 0o777, createHash("sha256").update(readFileSync(file)).digest("hex")]
    }
  }
  for (const path of outputs) visit(path)
  return result
}

function native(root, ids = tasks, currency = "EUR") {
  for (const { id, command: [bin, ...args], env } of graph.tasks) {
    if (!ids.includes(id)) continue
    execFileSync(bin, args, {
      cwd: root,
      env: { ...process.env, ...env, PWD: "/workspace", CURRENCY: currency, TMPDIR: scratch },
      stdio: "inherit"
    })
  }
}

function toolDiagnostic({ stderr, stdout }) {
  const text = stripVTControlCharacters(`${stderr}\n${stdout}`).replace(/\uFFFD\[[\d;]*m/g, "")
  const diagnostic = /\berror (?:TS|NG)-?\d+: .+|^(?:\w*error(?: ?\[\w+\])?|fatal (?:runtime )?error|rustc|node): .+/i
  return text.split(/\r?\n/)
    .map(line => line.slice(0, 2048).replace(/\p{C}/gu, "").trim().replace(/\S*[/\\]\S*/g, "[path]"))
    .map(line => line.match(diagnostic)?.[0])
    .filter(line => line && !line.includes("="))
    .slice(0, 3).join("\n").slice(0, 600)
}

function commandDiagnostic(root, stdout) {
  const unavailable = "\nFixture command diagnostic unavailable."
  try {
    const { message } = JSON.parse(stdout)
    const failed = /task ([a-z:-]+) attempt (\d+): command failed with exit code/.exec(message)
    if (!failed || !tasks.includes(failed[1])) return ""
    const runId = /`yeti task logs (\d+-\d+)`/.exec(message)?.[1]
    if (!runId) return unavailable
    const { logs } = yeti(root, ["task", "logs", runId])
    const log = logs.find(item =>
      item.runId === runId && item.taskId === failed[1] && item.attempt === Number(failed[2]))
    if (!log) return unavailable
    const excerpt = toolDiagnostic(log)
    return excerpt ? `\n${log.taskId} diagnostic:\n${excerpt}` : unavailable
  } catch {
    return unavailable
  }
}

function yeti(root, args, expected = 0) {
  const result = spawnSync("yeti", args, { cwd: root, encoding: "utf8" })
  if (result.error) throw result.error
  const diagnostic = expected === 0 && result.status === 1 && args[0] === "task" && args[1] === "run"
    ? commandDiagnostic(root, result.stdout) : ""
  assert.equal(result.status, expected, `yeti ${args.join(" ")}: ${result.stdout}${result.stderr}${diagnostic}`)
  const reply = JSON.parse(result.stdout)
  assert.equal(reply.ok, expected === 0)
  if (args[0] === "task") assert.equal(reply.version, 1)
  return expected ? reply : reply.data
}

function run(root, args, decisions) {
  const result = yeti(root, ["task", "run", ...args])
  assert.equal(result.state, "succeeded")
  assert.equal(result.attempts.length, Object.keys(decisions).length)
  assert.deepEqual(Object.fromEntries(result.attempts.map(a => [a.taskId, a.cache])), decisions)
  for (const attempt of result.attempts) {
    assert.equal(attempt.state, "succeeded")
    assert.equal(attempt.exitCode, attempt.cache === "hit" ? null : 0)
  }
  return result
}

const expect = (ids, decision) => Object.fromEntries(ids.map(id => [id, decision]))
const saveGraph = (root, value) => write(root, ".yeti/tasks.ts", `export default ${JSON.stringify(value)}\n`)
const restore = (root, file) => write(root, file, read(fixture, file))

function task_07_cross_worktree(first, second, control) {
  const baseline = digest(control)
  const runs = []
  for (const [root, decision] of [[first, "miss"], [first, "hit"], [second, "hit"]]) {
    clean(root)
    const result = run(root, [], expect(tasks, decision))
    assert.deepEqual(result.warnings, [])
    assert.deepEqual(digest(root), baseline)
    runs.push(result.runId)
  }
  assert.equal(new Set(runs).size, 3)
  assert.notEqual(first, second)
  const tagged = structuredClone(graph)
  tagged.tasks.find(task => task.id === "cart:build").tags.push("ts")
  saveGraph(second, tagged)
  clean(second, [cartDist])
  const updated = run(second, ["cart:test"], expect(carts, "hit"))
  const tags = id => yeti(second, ["task", "inspect", id]).run.graph.tasks
    .find(task => task.id === "cart:build").tags
  assert.deepEqual(tags(runs[0]), ["typescript"])
  assert.deepEqual(tags(updated.runId), ["ts", "typescript"])
  assert.deepEqual(digest(second), baseline)
  restore(second, ".yeti/tasks.ts")
  console.log("task_07_cross_worktree: cold, repeat and second worktree match the control")
  return runs
}

function task_07_invalidation(first, second, control) {
  const baseline = digest(first)
  for (const [file, value, currency] of [
    [tea, "147\n"],
    ["packages/javascript/discount.json", "15\n"],
    ["packages/javascript/items/milk.json", "50\n"],
    [catalog, read(fixture, catalog).replace(" - discount", " + 1 - discount")],
    [null, null, "USD"]
  ]) {
    for (const root of [second, control]) {
      clean(root, [price])
      if (file) write(root, file, value)
    }
    native(control, prices, currency)
    if (nativeOnly) {
      native(second, prices, currency)
    } else {
      if (currency) {
        const changed = structuredClone(graph)
        changed.tasks.find(task => task.id === "prices:build").env = { CURRENCY: currency }
        saveGraph(second, changed)
      }
      clean(second, [cartDist])
      run(second, ["prices:test", "cart:test"], { ...expect(prices, "miss"), ...expect(carts, "hit") })
    }
    const actual = digest(second)
    assert.notEqual(actual[price][1], baseline[price][1])
    assert.deepEqual(actual, digest(control))
    assert.deepEqual(digest(first), baseline)
    for (const root of [second, control]) {
      if (!file) restore(root, ".yeti/tasks.ts")
      else if (existsSync(join(fixture, file))) restore(root, file)
      else remove(join(root, file))
    }
  }
  console.log("task_07_invalidation: child input, probe, listing, tool and environment")
}

function task_07_conflicts(root) {
  const duplicate = structuredClone(graph)
  duplicate.tasks.push(duplicate.tasks[0])
  saveGraph(root, duplicate)
  const invalid = yeti(root, ["task", "run"], 2)
  assert.match(invalid.message, /duplicate.*prices:build/)
  for (const missing of [true, false]) {
    const changed = structuredClone(graph)
    const flag = missing ? "--warn-missing" : "--warn-double-write"
    const probe = missing ? "cart:before-read" : "cart:before-write"
    const target = missing ? "prices:test" : "prices:duplicate"
    const conflict = missing ? "missing dependency" : "double write"
    const find = id => changed.tasks.find(task => task.id === id)
    changed.tasks.push({ ...find("cart:test"), id: probe })
    if (missing) find(target).deps = [probe]
    else changed.tasks.push({ ...find("prices:build"), id: target, deps: [probe, "prices:build"] })
    saveGraph(root, changed)
    const reset = () => clean(root, missing ? [cartDist] : [cartDist, price])
    reset()
    const failure = yeti(root, ["task", "run", target], 1)
    reset()
    const ids = ["cart:build", probe, target]
    if (!missing) ids.push("prices:build")
    const warned = run(root, [target, flag], expect(ids, "bypass"))
    for (const detail of [conflict, target, "prices:build", price]) {
      assert.ok(failure.message.includes(detail), failure.message)
      assert.ok(warned.warnings.some(message => message.includes(detail)), warned.warnings.join("\n"))
    }
    clean(root, [cartDist])
    run(root, [probe], { "cart:build": "hit", [probe]: "miss" })
    if (missing) {
      write(root, tea, "130\n")
      clean(root, [cartDist])
      const stale = yeti(root, ["task", "run", target, flag], 1)
      assert.match(stale.message, /stale.*prices:build.*price\.mjs/)
      restore(root, tea)
    }
  }
  restore(root, ".yeti/tasks.ts")
  console.log("task_07_conflicts: invalid graph, stale writer and both warning policies")
}

function task_07_history(root, earlier) {
  clean(root, [cartDist])
  write(root, cart, `${read(fixture, cart)}\nexport const tax: number = "invalid"\n`)
  const failure = yeti(root, ["task", "run", "cart:test"], 1)
  assert.match(failure.message, /cart:build.*command failed/)
  const [failed] = yeti(root, ["task", "history", "--limit", "1"]).runs
  assert.equal(failed.state, "failed")
  const detail = yeti(root, ["task", "inspect", failed.id])
  assert.deepEqual(detail.attempts.map(a => [a.taskId, a.attempt, a.state]), [["cart:build", 1, "failed"]])
  const [log] = yeti(root, ["task", "logs", failed.id]).logs
  assert.match(toolDiagnostic(log), /TS2322/)
  write(root, cart, `${read(fixture, cart)}\nexport const tax: number = 8\n`)
  const retry = run(root, ["cart:test"], expect(carts, "miss"))
  const before = yeti(root, ["task", "history", "--limit", "100"])
  assert.deepEqual(before.runs.slice(0, 2).map(r => r.id), [retry.runId, failed.id])
  for (const id of earlier) assert.ok(before.runs.some(run => run.id === id))
  const cleared = yeti(root, ["task", "cache", "clear"])
  assert.ok(cleared.entries > 0 && cleared.reclaimedBytes > 0)
  assert.deepEqual(cleared.failures, [])
  assert.deepEqual(yeti(root, ["task", "history", "--limit", "100"]), before)
  assert.deepEqual(yeti(root, ["task", "inspect", failed.id]), detail)
  clean(root, [cartDist])
  run(root, ["cart:test"], expect(carts, "miss"))
  console.log("task_07_history: failed compiler, manual retry and cache clearing")
}

function task_07_template_error(root) {
  const { command: [bin, ...args] } = graph.tasks.find(task => task.id === "product-card:build")
  const missingRss = ["--import", "./packages/angular/force-missing-rss.mjs", ...args]
  const baseline = digest(root)
  clean(root, ["packages/angular/dist"])
  execFileSync(bin, missingRss, { cwd: root, stdio: "inherit" })
  assert.deepEqual(digest(root), baseline)
  write(root, "packages/angular/product-card.html", "<article>{{ missing }}</article>\n")
  for (const command of [args, missingRss]) {
    clean(root, ["packages/angular/dist"])
    const result = spawnSync(bin, command, { cwd: root, encoding: "utf8" })
    assert.equal(result.status, 1)
    assert.match(toolDiagnostic(result), /TS2339: Property 'missing'/)
    assert.ok(!existsSync(join(root, "packages/angular/dist/product-card.js")))
  }
  console.log("task_07_template_error: identical Angular output and template rejection with and without RSS")
}

assert.deepEqual(process.argv.slice(2), nativeOnly ? ["--native"] : [])
if (!nativeOnly) assert.equal(process.platform, "linux", "Run in the Yeti Linux guest or use --native for samples only")
assert.ok(existsSync(join(fixture, "node_modules/typescript")), "Install the locked workspace dependencies first")
const control = join(scratch, "control")
const views = []
process.umask(0o022)
mkdirSync(scratch, { mode: 0o700 })
try {
  execFileSync("git", ["init", "-q", "-b", "main", control])
  populate(control)
  native(control)
  console.log("task_07_control: all five native builds and tests passed")
  const [first, second] = ["market1", "market2"].map(name => {
    let root
    if (nativeOnly) {
      root = join(scratch, name)
      execFileSync("git", ["-C", control, "worktree", "add", "-q", "--orphan", "-b", name, root])
    } else {
      const record = yeti(scratch, ["create", "demo", "main", name])
      assert.equal(record.state, "ready")
      root = record.path
      for (const file of readdirSync(fixture)) assert.ok(!existsSync(join(root, file)), `Unexpected ${file}`)
      views.push(record)
    }
    populate(root)
    return root
  })
  if (nativeOnly) {
    for (const root of [first, second]) {
      native(root)
      assert.deepEqual(digest(root), digest(control))
    }
    task_07_invalidation(first, second, control)
  } else {
    const earlier = task_07_cross_worktree(first, second, control)
    task_07_conflicts(second)
    task_07_invalidation(first, second, control)
    task_07_history(second, earlier)
  }
  task_07_template_error(control)
  if (nativeOnly) console.log("task_07_native: samples only. No Yeti guest checks ran.")
} finally {
  for (const { name, path } of views) {
    clean(path, readdirSync(fixture))
    yeti(scratch, ["remove", name])
  }
  remove(scratch)
}
