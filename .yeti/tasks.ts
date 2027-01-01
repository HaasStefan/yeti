import { execFileSync } from "node:child_process"
import { relative } from "node:path"
import type { Resolver } from "../packages/task/dsl/index.ts"

type CargoPackage = {
  name: string
  edition: string
  targets: { kind: string[]; src_path: string }[]
}

const resolve: Resolver = ({ root, task, graph }) => {
  const metadata = execFileSync("cargo", [
    "metadata", "--no-deps", "--offline", "--locked", "--format-version=1"
  ], { cwd: root, encoding: "utf8" })
  const { packages }: { packages: CargoPackage[] } = JSON.parse(metadata)
  const formats = packages.flatMap(({ name, edition, targets }) => {
    const roots = targets
      .filter(({ kind }) => kind.includes("lib") || kind.includes("bin"))
      .map(({ src_path }) => relative(root, src_path))
      .sort()
    if (!roots.length) return []
    return task({
      id: `rust:fmt:${name}`,
      name: `Check ${name} formatting`,
      package: name,
      kind: "lint",
      command: ["rustfmt", "--check", "--edition", edition, ...roots]
    })
  })
  return graph([
    ...formats,
    task({
      id: "dashboard:test",
      name: "Test the Task dashboard",
      package: "yeti-task",
      kind: "test",
      command: [
        "node", "--experimental-default-type=module", "--test", "--experimental-test-isolation=none",
        "packages/task/web/tests/*.test.mjs"
      ]
    })
  ])
}

export default resolve
