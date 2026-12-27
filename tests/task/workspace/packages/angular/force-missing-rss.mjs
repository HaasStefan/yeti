import assert from "node:assert/strict"

let calls = 0
process.memoryUsage = Object.assign(() => {
  calls++
  throw Object.assign(new Error("RSS unavailable"), {
    code: "ENOENT",
    syscall: "uv_resident_set_memory"
  })
}, process.memoryUsage)
process.on("exit", () => assert.ok(calls > 0, "ngc did not request heap usage"))
