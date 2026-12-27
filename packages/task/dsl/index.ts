import { registerHooks } from "node:module"
import { pathToFileURL } from "node:url"

export type Task = {
  id: string
  name: string
  command: readonly [string, ...string[]]
  deps?: readonly string[]
  cwd?: string
  env?: Record<string, string>
  package?: string | null
  kind?: string | null
  tags?: readonly string[]
  labels?: Record<string, string>
  cpu?: number | null
  memoryMiB?: number | null
  weight?: number
  priority?: number
  ignoreEnv?: readonly string[]
  ignorePaths?: readonly string[]
}

export type Graph = { version: 1; tasks: readonly Task[] }
export type Resolver = (context: {
  root: string
  task: typeof task
  graph: typeof graph
}) => Graph | Promise<Graph>

export function task(input: Omit<Task, "name"> & { name?: string }): Task {
  return { name: input.id, ...input }
}

export function graph(tasks: readonly Task[]): Graph {
  return { version: 1, tasks }
}

export async function run(): Promise<void> {
  const root = process.cwd()
  const directory = pathToFileURL(".yeti/").href
  const url = new URL("tasks.ts", directory).href
  registerHooks({
    load(id, context, next) {
      if (id.startsWith(directory) && id.endsWith(".ts")) context.format = "module-typescript"
      return next(id, context)
    },
  })
  const entry: Graph | Resolver = (await import(url)).default
  const result = typeof entry === "function" ? await entry({ root, task, graph }) : entry
  if (!result || typeof result !== "object" || Array.isArray(result)) {
    throw new TypeError("Export a default graph object or a resolver returning { version: 1, tasks }")
  }
  if (Array.isArray(result.tasks) && result.tasks.some(Array.isArray)) {
    throw new TypeError("Each entry in tasks must be a task object")
  }
  const json = JSON.stringify(result, function (key, value) {
    const input = this[key]
    if (input && typeof input === "object" && typeof input.toJSON === "function") {
      throw new TypeError(`Expected a JSON value without a toJSON override for ${key}`)
    }
    if (input && typeof input === "object" && !Array.isArray(input)) {
      const prototype = Object.getPrototypeOf(input)
      if (prototype !== Object.prototype && prototype !== null) {
        throw new TypeError(`Expected a plain JSON object for ${key}`)
      }
    }
    if (typeof value === "number" && !Number.isSafeInteger(value)) {
      throw new TypeError(`Expected a safe integer for ${key}`)
    }
    if (["undefined", "function", "symbol", "bigint"].includes(typeof value)) {
      throw new TypeError(`Expected a JSON value for ${key}`)
    }
    return value
  })
  process.stdout.write("\x1e" + json + "\n")
}
