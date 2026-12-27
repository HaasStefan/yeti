import {existsSync} from "node:fs"

const items = ["a", "b", "c", "d", "e"]

export default function receipt({graph, task}) {
  if (Object.keys(process.env).some(key => key.startsWith("YETI_CI_"))) {
    throw new Error("Runner settings reached the resolver")
  }
  const check = (id: string, command: string, deps: string[] = [], cpu = 1) => task({
    id, deps, kind: "build", cpu, memoryMiB: 128,
    command: ["sh", "-ec", `test "$PWD" = /workspace
      test -z "$YETI_CI_KEY$YETI_CI_CERT$YETI_CI_ALLOWLIST"
      ${command}`],
  })
  return graph([
    ...items.map(item => check(`item-${item}`, `
      read -r delay < delay
      sleep "$delay"
      read -r units cents < ${item}
      echo "${item} $((units * cents))" > line-${item}
      if test -e conflict; then echo "${item}" > disputed; fi
      ${item === "a" ? "cat payload > carried" : ""}
    `)),
    check("receipt", "cmp payload carried; cat line-a line-b line-c line-d line-e > receipt",
          items.map(i => `item-${i}`), existsSync("require-peer") ? 2 : 1),
    check("verify", "cmp expected receipt; cmp payload carried; echo verified > verdict", ["receipt"]),
  ])
}
