function pair(packageName: string, folder: string, build: string[], deps: string[] = []) {
  const id = `${packageName}:build`
  const info = { package: `@market/${packageName}`, tags: [folder] }
  return [
    {
      ...info,
      id,
      name: `Build ${packageName}`,
      kind: "build",
      command: build,
      deps
    },
    {
      ...info,
      id: `${packageName}:test`,
      name: `Test ${packageName}`,
      kind: "test",
      command: ["node", `packages/${folder}/test.mjs`],
      deps: [id]
    }
  ]
}

const tsc = ["node", "node_modules/typescript/bin/tsc", "-p"]

export default {
  version: 1,
  tasks: [
    ...pair("prices", "javascript", ["node", "packages/javascript/build.mjs"]),
    ...pair("cart", "typescript", [...tsc, "packages/typescript"]),
    ...pair("product-card", "angular", [
      "node", "--import", "./packages/angular/ngc-heap.mjs",
      "node_modules/@angular/compiler-cli/bundles/src/bin/ngc.js", "-p", "packages/angular"
    ]),
    ...pair("receipt", "react", [...tsc, "packages/react"]),
    {
      id: "checkout:native",
      name: "Compile checkout calculator",
      kind: "build",
      package: "@market/checkout",
      tags: ["rust"],
      command: [
        "rustc", "--edition=2021", "-C", "strip=symbols", "packages/polyglot/checkout.rs",
        "-o", "packages/polyglot/checkout"
      ],
      deps: []
    },
    ...pair("checkout", "polyglot", ["node", "packages/polyglot/build.mjs"], ["checkout:native"])
  ]
}
