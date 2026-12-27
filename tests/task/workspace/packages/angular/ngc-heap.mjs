import { getHeapStatistics } from "node:v8"

const memoryUsage = process.memoryUsage
process.memoryUsage = Object.assign(() => {
  try {
    return memoryUsage()
  } catch (error) {
    if (error?.code !== "ENOENT" || error.syscall !== "uv_resident_set_memory") throw error
    return { heapUsed: getHeapStatistics().used_heap_size }
  }
}, memoryUsage)
