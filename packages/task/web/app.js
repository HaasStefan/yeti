const fields = {name: "Name", package: "Package", kind: "Kind", tag: "Tag", state: "Outcome", cache: "Cache"}
const missing = "Missing"
const count = (n, one, many = `${one}s`) => `${n} ${n === 1 ? one : many}`
const duration = ms => ms == null ? "Unknown" : ms < 1000 ? `${ms} ms` : `${+(ms / 1000).toFixed(3)} s`
const memory = kib => kib < 1024 ? `${kib} KiB` : kib < 1048576 ? `${+(kib / 1024).toFixed(2)} MiB` : `${+(kib / 1048576).toFixed(2)} GiB`
const title = text => text ? text[0].toUpperCase() + text.slice(1) : missing
const failed = state => state === "failed" || state === "interrupted"
const replay = span => span.cache === "hit"
const elapsed = span => span.endMs == null ? null : span.endMs - span.startMs
const runTime = run => run.finishedMs == null ? null : run.finishedMs - run.startedMs
const date = run => new Date(run.startedMs).toLocaleString("en-GB", {dateStyle: "medium", timeStyle: "medium"})
const typeColors = {lint: "#007f75", build: "#7140e8", test: "#1064e4", e2e: "#af2a9d", check: "#0978a5", setup: "#5651bf"}
const customColors = ["#3361dd", "#0078ae", "#0473c8", "#00815f", "#007e78", "#7342ed",
  "#9b3ac8", "#4c64ca", "#2172b8", "#0074b3", "#1067eb", "#653cde"]
const tags = node => [...new Set(node.tags.map(tag => tag.normalize()))].sort()
const quote = text => /[\s"\\?]/.test(text) ? JSON.stringify(text) : text

export function term({field, value}) {
  const key = field.includes(":") ? JSON.stringify(field) : quote(field)
  return `${key}:${value == null ? "?" : quote(value)}`
}

export function parseFilters(text) {
  const terms = []
  const part = /(?:"(?:[^"\\]|\\.)*"|[^\s":]+)|:/gy
  const read = () => {
    const token = part.exec(text)?.[0]
    if (!token || token === ":") throw Error('Enter a value after each field, for example kind:build.')
    return token.startsWith('"') ? JSON.parse(token) : token
  }
  text = text.normalize().trim()
  while (part.lastIndex < text.length) {
    const first = read()
    let field = "search"
    let value = first
    if (text[part.lastIndex] === ":") {
      part.lastIndex++
      const known = Object.hasOwn(fields, first) || ["id", "search", "status"].includes(first) || /^labels\..+/.test(first)
      const start = part.lastIndex
      if (text[start] === '"') value = read()
      else {
        while (part.lastIndex < text.length && !/\s/.test(text[part.lastIndex])) part.lastIndex++
        value = text.slice(start, part.lastIndex)
        if (value === "?") value = null
      }
      if (known) field = first === "status" ? "state" : first
      else value = text.slice(start - first.length - 1, part.lastIndex)
    }
    if (value === "" || (field === "search" && value == null) || (part.lastIndex < text.length && !/\s/.test(text[part.lastIndex]))) {
      throw Error(`Check the value for ${field}. Quote values that contain spaces.`)
    }
    terms.push({field, value})
    while (/\s/.test(text[part.lastIndex])) part.lastIndex++
  }
  return terms
}

export function taskColor(node) {
  const key = node.kind?.normalize()
  if (!key) return "#606978"
  if (Object.hasOwn(typeColors, key)) return typeColors[key]
  let hash = 2166136261
  for (let i = 0; i < key.length; i++) hash = Math.imul(hash ^ key.charCodeAt(i), 16777619)
  return customColors[((hash ^ (hash >>> 16)) >>> 0) % customColors.length]
}

export function metrics(attempts) {
  const first = attempts[0]
  const last = attempts.at(-1)
  const executions = attempts.filter(span => !replay(span))
  return {
    wall: last?.endMs == null ? null : last.endMs - first.startMs,
    cpu: executions.reduce((sum, span) => sum + span.cpuMs, 0),
    peak: executions.reduce((max, span) => Math.max(max, span.peakKiB), 0),
    retries: Math.max(0, executions.length - 1)
  }
}

export function recordEvents(store, events) {
  for (const event of events) {
    if (event.sequence <= store.sequence) continue
    store.sequence = event.sequence
    store.time = Math.max(store.time, event.elapsedMs)
    if (event.kind === "guestResource" || event.kind === "guestResourceUnavailable") {
      store.guest ??= []
      store.guest.push(event)
      continue
    }
    if (event.taskId && ["resource", "sample", "retry", "assigned", "cache", "queued", "warning"].includes(event.kind)) {
      if (!store.tasks.has(event.taskId)) store.tasks.set(event.taskId, [])
      store.tasks.get(event.taskId).push(event)
    }
  }
}

const $ = id => document.getElementById(id)
function el(tag, cls, ...contents) {
  const element = document.createElement(tag)
  if (cls) element.className = cls
  element.append(...contents)
  return element
}
function svg(tag, attrs) {
  const element = document.createElementNS("http://www.w3.org/2000/svg", tag)
  for (const [key, value] of Object.entries(attrs)) element.setAttribute(key, value)
  return element
}
function icon(id) {
  const image = svg("svg", {viewBox: "0 0 24 24", "aria-hidden": true})
  image.append(svg("use", {href: `#${id}`}))
  return image
}
function runStatus(state) {
  const image = icon(failed(state) ? "cross" : state === "succeeded" ? "check" : "clock")
  image.classList.add("status", failed(state) ? "failed" : state === "succeeded" ? "good" : "pending")
  return image
}
function taskOutcome(state) {
  const text = el("span", "taskState", title(state ?? "not executed"))
  if (state) text.dataset.state = state
  return text
}
function button(text, action, cls = "link") {
  const element = el("button", cls, text)
  element.type = "button"
  element.onclick = action
  return element
}
function dismiss(label, action) {
  const control = button("Close", action, "push link")
  control.setAttribute("aria-label", label)
  control.title = label
  return control
}
function choice(element, selected, label) {
  element.setAttribute("aria-pressed", selected)
  element.setAttribute("aria-label", label)
  element.title = label
  element.dataset.focus = label
  return element
}
function message(id, text) {
  $(id).textContent = text
  $(id).hidden = !text
}
function empty(heading, ...body) {
  return el("div", "empty", el("h2", "", heading), ...body)
}
function accent(element, node) {
  element.style.setProperty("--accent", taskColor(node))
  return element
}

const runURL = id => `/api/runs/${encodeURIComponent(id)}`
async function api(url, body, signal) {
  const options = body ? {method: "POST", headers: {"Content-Type": "application/json"}, body: JSON.stringify(body)} : {}
  const response = await fetch(url, {...options, signal, cache: "no-store"})
  const reply = await response.json()
  if (!response.ok || !reply.ok) {
    const error = Error(response.status === 413 && url === "/api/graph" ? "Too much data. Narrow the task filters and retry." :
      reply.message || `Request failed (${response.status}).`)
    error.status = response.status
    error.code = reply.error
    throw error
  }
  return reply.data
}

async function taskPage(params, signal) {
  const requestId = crypto.randomUUID()
  const cancel = () => api("/api/cancel", {requestId}).catch(() => {})
  signal.addEventListener("abort", cancel, {once: true})
  try {
    const result = await api("/api/graph", {requestId, limit: 100, ...params}, signal)
    signal.throwIfAborted()
    if (result.requestId !== requestId) throw Error("Task request changed. Refresh the view.")
    return result
  } finally {
    signal.removeEventListener("abort", cancel)
  }
}

const fresh = () => ({index: 0, cursors: [null], top: 0, otherTop: 0, limit: 100})
let timelineView = fresh()
let mode = "waterfall"
let timelineMode = "waterfall"
let timeWindow, cursorMs, rowFocus
let runExtent = 0
let filters = []
let detail, events, selected, attempt, pollTimer, request, session
let comparing, compareRequest, logRequest, pickerRequest
let rendered
let inspectorOrigin, returningFocus = false
let labelKeys = new Set()
const activeSpan = () => selected?.attempts.find(span => span.attempt === attempt) ?? selected?.attempts.at(-1)
const taskEvents = node => (events.tasks.get(node.id) ?? []).filter(event => event.sequence <= timelineView.page.sequence)
const activeTerms = () => filters.map(term).join(" ")
const mobile = () => matchMedia("(max-width: 760px)").matches
let projectPage = "runs"
let managementRequest

function updateTitle() {
  const name = projectPage === "runs" && detail ? `Run ${detail.run.id} · ${detail.run.project}` : title(projectPage)
  document.title = `${name} · Yeti Task`
}

async function showProject(page) {
  managementRequest?.abort()
  projectPage = page
  document.body.dataset.page = page
  updateTitle()
  for (const control of $("projectNav").children) {
    if (control.dataset.page === page) control.setAttribute("aria-current", "page")
    else control.removeAttribute("aria-current")
  }
  const host = $("management")
  host.hidden = page === "runs"
  host.replaceChildren()
  $("dashboard").inert = !host.hidden
  setInspector(!$("inspector").hidden)
  if (host.hidden) return
  managementRequest = new AbortController()
  const {signal} = managementRequest
  const root = el("div", `management ${page}Page`)
  root.append(empty(`Loading ${page}…`))
  host.append(root)
  host.scrollTop = 0
  if (page === "worktrees") $("worktreesStyle").disabled = false
  try {
    const module = page === "cache" ? await import("./cache.js") : await import("./worktrees.js")
    signal.throwIfAborted()
    await module.mount(root, {api, signal, el, button})
  } catch (error) {
    if (signal.aborted) return
    root.replaceChildren(empty(`Could not open ${page}`, error.message, button("Retry", () => showProject(page))))
  }
}

function buildQuery() {
  const query = {runId: detail.run.id, snapshotVersion: detail.snapshotVersion, sequence: "latest", filters}
  if (rowFocus) query.timeRange = {startMs: rowFocus.start, endMs: rowFocus.end}
  return query
}

function updateRun() {
  const {run, taskCount} = detail
  updateTitle()
  $("project").textContent = run.project
  $("run").textContent = `Run #${run.id}`
  $("outcome").replaceChildren(runStatus(run.state), title(run.state))
  const summary = $("summary")
  summary.replaceChildren()
  if (runTime(run) != null) summary.append(el("span", "row", icon("clock"), el("code", "", duration(runTime(run)))))
  summary.append(el("span", "row", icon("layers"), count(taskCount, "task")))
  if (run.revision) {
    const revision = el("span", "row", icon("commit"), el("code", "", run.revision.slice(0, 8)))
    revision.title = run.revision
    summary.append(revision)
  }
  summary.append(el("span", "row date", icon("calendar"), date(run)))
  summary.title = `Event ${events.sequence}`
  updateHistory()
  $("welcome").hidden = true
  $("dashboard").hidden = false
}

function setInspector(open) {
  $("inspector").hidden = !open
  $("workerTip").hidden = true
  for (const item of document.querySelectorAll("#rail, #dashboard header, .tools, #filters, #visual")) {
    item.inert = projectPage === "runs" && open && mobile()
  }
}

function clearView() {
  rendered = undefined
  for (const id of ["canvas", "page", "patterns"]) $(id).replaceChildren()
  setInspector(false)
  $("workerTip").hidden = true
}

function switchRun(id) {
  if (projectPage !== "runs") {
    showProject("runs")
    if (id === detail?.run.id) return
  }
  session?.abort()
  request?.abort()
  request = null
  clearTimeout(pollTimer)
  session = new AbortController()
  detail = selected = attempt = undefined
  timeWindow = cursorMs = rowFocus = undefined
  runExtent = 0
  events = {sequence: 0, time: 0, tasks: new Map()}
  labelKeys = new Set()
  timelineView = fresh()
  clearView()
  logRequest?.abort()
  logRequest = null
  closeCompare()
  message("notice", "")
  $("dashboard").hidden = true
  $("latest").hidden = true
  $("welcome").hidden = false
  $("welcome").textContent = "Loading local run…"
  poll(id, session.signal)
}

async function poll(id, signal) {
  let delay = 2200
  try {
    if (!id || (detail && detail.run.state !== "running")) {
      const {runs, next} = await api("/api/runs?limit=25", null, signal)
      signal.throwIfAborted()
      id ??= runs[0]?.id
      updateHistory(runs, next)
      $("latest").hidden = !runs.length || runs[0].id === id
      $("latest").onclick = () => switchRun(runs[0].id)
      if (!id) $("welcome").replaceChildren(empty("No runs yet", el("p", "", "Start a build in this repository. This page updates automatically."), el("code", "", "yeti task run")))
    }
    if (id && (!detail || detail.run.state === "running" || $("refresh").dataset.state !== "online")) {
      const latest = await api(`${runURL(id)}?attempts=0`, null, signal)
      signal.throwIfAborted()
      const changed = detail?.sequence !== latest.sequence || detail?.run.state !== latest.run.state
      detail = latest
      updateRun()
      if (mode === "logs") {
        if (!logRequest) openLogs()
      } else if (!request && (!timelineView.page || (changed && !timelineView.page.next && !timelineView.index))) loadPage()
      const previousSequence = events.sequence
      while (events.sequence < latest.sequence) {
        const page = await api(`${runURL(id)}/events?after=${events.sequence}&limit=500`, null, signal)
        signal.throwIfAborted()
        const before = events.sequence
        recordEvents(events, page.events)
        if (events.sequence === before) throw Error("Waiting for the next event page.")
      }
      updateRun()
      if (activeViewport() && !request && previousSequence !== events.sequence) render()
    }
    $("connectionState").textContent = detail?.run.state === "running" ? "Live" : "Local server"
    $("refresh").dataset.state = "online"
    message("connection", "")
    if (detail && detail.run.state !== "running") delay = 10000
  } catch (error) {
    if (signal.aborted) return
    delay = 4500
    $("connectionState").textContent = "Reconnect"
    $("refresh").dataset.state = "offline"
    message("connection", `${error.message} Check that yeti task serve is running. Retrying automatically.`)
    if (!detail) $("welcome").replaceChildren(empty("Connection unavailable", button("Retry now", refresh)))
  }
  if (!signal.aborted) pollTimer = setTimeout(() => poll(id, signal), delay)
}

function refresh() {
  session?.abort()
  clearTimeout(pollTimer)
  session = new AbortController()
  $("refresh").dataset.state = "connecting"
  poll(detail?.run.id, session.signal)
  if (detail) {
    if (mode === "logs") $("logRefresh")?.click()
    else resetPage()
  }
}

export function visibleTask(nodes, activeId, previousId) {
  return nodes.find(node => node.id === activeId)
    ?? nodes.find(node => node.id === previousId)
}

function restoreSelection(view) {
  const visible = visibleTask(view.page.nodes, selected?.id, view.selection)
  if (selected?.id !== visible?.id) {
    attempt = visible && visible.id === view.selection ? view.attempt : undefined
  }
  selected = visible
  if (comparing && comparing.task !== selected?.id) compareWith(comparing.run)
}

export function taskCursor(page, index, limit, taskCount) {
  if (page.nodes.length < limit || (index + 1) * limit >= taskCount) return null
  return page.next
}

async function loadPage(index = 0, cursor = null) {
  request?.abort()
  const controller = request = new AbortController()
  const view = timelineView
  const {signal} = controller
  message("notice", "")
  $("canvas").setAttribute("aria-busy", "true")
  const retainTimeline = rendered?.mode === mode && $("taskRows")
  if (!activeViewport() && !retainTimeline) {
    clearView()
    $("canvas").append(empty("Loading tasks…"))
  }
  try {
    const params = cursor == null ? {query: buildQuery()} : {viewId: view.page.viewId, cursor}
    const page = index === 0 && view.index > 0 ? view.first :
      await taskPage({...params, limit: view.limit}, signal)
    signal.throwIfAborted()
    if (cursor != null && page.viewId !== view.page.viewId) throw Error("Task results changed. Refresh the query.")
    if (index > view.index && !page.nodes.length) {
      view.page.next = null
      renderPage(view)
      return
    }
    page.next = taskCursor(page, index, view.limit, detail.taskCount)
    if (!index) view.first = page
    view.page = page
    view.cursors[index] = cursor
    if (view.index !== index) view.top = view.otherTop = 0
    view.index = index
    for (const node of page.nodes) for (const key of Object.keys(node.labels)) labelKeys.add(key)
    restoreSelection(view)
    render()
  } catch (error) {
    if (signal.aborted) return
    if (error.status === 409 && cursor != null) return resetPage()
    if (error.status === 413 && view.limit > 1) {
      timelineView = {...fresh(), limit: Math.floor(view.limit / 2)}
      return loadPage()
    }
    message("notice", `${error.message} `)
    $("notice").append(button("Retry query", resetPage))
    if (!activeViewport() && !retainTimeline) $("canvas").replaceChildren(empty("Could not load tasks"))
  } finally {
    if (request === controller) {
      request = null
      $("canvas").setAttribute("aria-busy", "false")
    }
  }
}

function resetPage() {
  timelineView = fresh()
  loadPage()
}

export function viewportFor(rendered, mode, view) {
  if (rendered?.mode === mode && rendered.view === view && rendered.index === view.index) return rendered.viewport
}

const activeViewport = () => viewportFor(rendered, mode, timelineView)

function savePosition() {
  const viewport = activeViewport()
  if (!viewport) return
  timelineView.top = viewport.scrollTop
}

function focusRows(range) {
  if (!range) {
    if (!rowFocus) return
    const {saved, savedMode} = rowFocus
    rowFocus = undefined
    if (mode !== savedMode) [saved.top, saved.otherTop] = [saved.otherTop ?? 0, saved.top]
    timelineView = saved
    request?.abort()
    request = null
    $("canvas").setAttribute("aria-busy", "false")
    showMode(mode)
    return
  }
  if (range.start === rowFocus?.start && range.end === rowFocus?.end) return
  if (!rowFocus) {
    savePosition()
    rowFocus = {saved: timelineView, savedMode: mode}
  }
  Object.assign(rowFocus, range)
  timelineView = {...fresh(), selection: selected?.id, attempt}
  loadPage()
}

function showMode(next, focus) {
  if (next !== mode) {
    if (mode === "logs") {
      logRequest?.abort()
      logRequest = null
    } else if (activeViewport()) {
      timelineView.selection = selected?.id
      timelineView.attempt = attempt
      savePosition()
    }
    request?.abort()
    request = null
    $("canvas").setAttribute("aria-busy", "false")
    mode = next
    if (mode !== "logs" && timelineMode !== mode) {
      timelineMode = mode
      const top = timelineView.top
      timelineView.top = timelineView.otherTop
      timelineView.otherTop = top
    }
  }
  for (const id of ["waterfall", "workers", "logs"]) $(id).setAttribute("aria-pressed", id === mode)
  $("compare").hidden = mode === "logs"
  $("canvas").classList.toggle("logs", mode === "logs")
  if (mode === "logs") {
    $("canvas").setAttribute("aria-label", "Yeti Task command output")
    return openLogs(focus)
  }
  $("canvas").setAttribute("aria-label", mode === "workers" ? "Virtual worker waterfall" : "Task waterfall")
  const view = timelineView
  if (!view.page || (!view.index && !view.page.next && view.page.sequence < detail.sequence)) return loadPage()
  message("notice", "")
  restoreSelection(view)
  render()
}

function select(node, number, origin) {
  const changed = selected?.id !== node.id
  const opening = $("inspector").hidden
  const focused = document.activeElement
  if (origin) inspectorOrigin = origin.dataset.focus
  if (!changed && number == null) number = attempt
  selected = node
  attempt = number
  timelineView.selection = node.id
  timelineView.attempt = number
  if (comparing && comparing.task !== node.id) compareWith(comparing.run)
  updateInspector()
  if (changed) $("taskBody").scrollTop = 0
  if (mobile() && opening) $("taskHeader").querySelector("button").focus({preventScroll: true})
  else if (focused.dataset.focus && !focused.isConnected) {
    const replacement = [...$("inspector").querySelectorAll("[data-focus]")].find(item => item.dataset.focus === focused.dataset.focus)
    replacement?.focus({preventScroll: true})
  }
}

function closeInspector() {
  const target = [...$("canvas").querySelectorAll("[data-focus]")].find(item => item.dataset.focus === inspectorOrigin)
    ?? $("canvas").querySelector('[aria-pressed="true"]') ?? $("canvas")
  closeCompare()
  inspectorOrigin = selected = attempt = undefined
  timelineView.selection = timelineView.attempt = undefined
  if (rowFocus) rowFocus.saved.selection = rowFocus.saved.attempt = undefined
  updateInspector()
  returningFocus = true
  target.focus({preventScroll: true})
  returningFocus = false
}

function updateInspector() {
  setInspector(Boolean(selected || (comparing && !mobile())))
  $("canvas").querySelector(".timeline")?.syncSelection()
  inspect(selected)
  renderComparison()
}

function applyFilters(next) {
  filters = next
  for (const filter of filters) if (filter.field.startsWith("labels.")) labelKeys.add(filter.field.slice(7))
  $("terms").value = activeTerms()
  $("clear").hidden = !filters.length
  timelineView = fresh()
  if (rowFocus) rowFocus.saved = fresh()
  showFilters()
  if (mode === "logs") return openLogs({stream: $("logStream")?.value})
  loadPage()
}

function showFilters() {
  const chips = $("filters")
  chips.replaceChildren()
  for (const [i, item] of filters.entries()) {
    const chip = button(`Remove ${term(item)}`, () => applyFilters(filters.filter((_, index) => index !== i)), "tag")
    chips.append(chip)
  }
}

const clamp = (number, min, max) => Math.max(min, Math.min(number, max))

export function timeRange(total, start, end) {
  const extent = Math.max(1, total)
  const width = clamp(Math.round(Math.abs(end - start)), 1, extent)
  const left = clamp(Math.round(Math.min(start, end)), 0, extent - width)
  return {start: left, end: left + width}
}

export function clipInterval(start, end, range) {
  if (end < range.start || start > range.end || (end > start && (end === range.start || start === range.end))) return null
  const size = range.end - range.start
  return {left: Math.max(0, start - range.start) / size, right: Math.min(size, end - range.start) / size}
}

export function touchTarget(left, right, previous, next, width) {
  const min = clamp(previous, 0, width - 3)
  const max = clamp(next, min + 3, width)
  const size = Math.min(24, max - min)
  return {left: clamp((left + right - size) / 2, min, max - size), width: size}
}

export function cursorSample(segments, time) {
  let lo = 0, hi = segments.length
  while (lo < hi) {
    const mid = Math.floor((lo + hi) / 2)
    if (segments[mid].start <= time) lo = mid + 1
    else hi = mid
  }
  const segment = segments[lo - 1]
  if (!segment || time > segment.end || (time === segment.end && segment.exclusive)) return null
  const fraction = (time - segment.start) / (segment.end - segment.start)
  return {cores: segment.cores, memoryMiB: segment.fromMiB + fraction * (segment.toMiB - segment.fromMiB)}
}

export function retryConnector(from, to) {
  if (!from || !to) return null
  const x = from.right - Math.min(16, (from.right - from.left) * .35)
  const u = to.left + Math.min(16, (to.right - to.left) * .35)
  const a = from.bottom + 9, b = to.bottom + 9
  const r = Math.min(7, Math.abs(u - x) / 4)
  const direction = Math.sign(b - a)
  let path = `M${x} ${from.bottom} C${x} ${a - 2} ${x + r / 2} ${a} ${x + r} ${a}`
  if (direction) {
    const middle = (x + u) / 2
    path += ` H${middle - r} Q${middle} ${a} ${middle} ${a + direction * r}`
    path += ` V${b - direction * r} Q${middle} ${b} ${middle + r} ${b}`
  }
  return `${path} H${u - r} C${u - r / 2} ${b} ${u} ${b - 2} ${u} ${to.bottom}`
}

const measured = event => event.kind === "sample" || event.kind === "resource"

export function utilization(nodes, eventsFor, extent) {
  const changes = new Map()
  const change = time => {
    if (!changes.has(time)) changes.set(time, {add: [], remove: [], delta: 0})
    return changes.get(time)
  }
  if (extent != null) {
    change(0)
    change(extent)
  }
  let total = 0, sampled = 0
  for (const node of nodes) {
    const attempts = new Map()
    for (const span of node.attempts) {
      if (replay(span)) continue
      attempts.set(span.attempt, {span})
      if (extent != null) {
        change(span.startMs).delta++
        change(span.endMs ?? extent).delta--
      }
      total++
    }
    for (const event of eventsFor(node)) {
      if (event.kind !== "resource") continue
      const group = attempts.get(event.attempt)
      if (!group) continue
      const {span, previous} = group
      const end = event.elapsedMs
      if (end < span.startMs || (span.endMs != null && end > span.endMs) || end < previous?.elapsedMs) continue
      const {cpuMs, memoryKiB} = event.data
      if (![cpuMs, memoryKiB].every(value => Number.isFinite(value) && value >= 0)) {
        group.previous = null
        continue
      }
      group.previous = event
      if (!previous || end === previous.elapsedMs || cpuMs < previous.data.cpuMs) continue
      const start = previous.elapsedMs
      const cores = (cpuMs - previous.data.cpuMs) / (end - start)
      const from = previous.data.memoryKiB / 1024
      const slope = (memoryKiB / 1024 - from) / (end - start)
      change(start).add.push({group, cores, start, from, slope})
      change(end).remove.push(group)
      if (!group.sampled) sampled++
      group.sampled = true
    }
  }
  const active = new Map()
  const segments = []
  let start, joined = false, running = 0
  for (const end of [...changes.keys()].sort((a, b) => a - b)) {
    if (start != null && (extent == null ? active.size > 0 : active.size === running)) {
      let cores = 0, fromMiB = 0, toMiB = 0
      for (const point of active.values()) {
        cores += point.cores
        fromMiB += point.from + (start - point.start) * point.slope
        toMiB += point.from + (end - point.start) * point.slope
      }
      segments.push({start, end, cores, fromMiB, toMiB, joined: extent == null ? joined : segments.at(-1)?.end === start})
    } else if (extent != null && segments.length && segments.at(-1).end === start) {
      segments.at(-1).exclusive = true
    }
    const {add, remove, delta} = changes.get(end)
    running += delta
    joined = add.some(point => active.has(point.group))
    for (const group of remove) active.delete(group)
    joined ||= active.size > 0
    for (const point of add) active.set(point.group, point)
    start = end
  }
  return {segments, sampled, total}
}

export function guestUtilization(events) {
  const segments = []
  let previous, memoryKiB
  for (const event of events) {
    if (event.kind !== "guestResource") {
      previous = null
      continue
    }
    const {data, elapsedMs: end} = event
    if (![end, data.cpuMs, data.memoryKiB].every(value => Number.isFinite(value) && value >= 0)) {
      previous = null
      continue
    }
    memoryKiB = data.memoryKiB
    if (previous && end > previous.elapsedMs && data.cpuMs >= previous.data.cpuMs) {
      const start = previous.elapsedMs
      const cores = (data.cpuMs - previous.data.cpuMs) / (end - start)
      segments.push({start, end, cores, fromMiB: previous.data.memoryKiB / 1024, toMiB: memoryKiB / 1024, joined: segments.at(-1)?.end === start})
    }
    previous = event
  }
  return {segments, source: "Guest", memoryKiB}
}

function resourceCurve(field, segments, origin, extent, id, label) {
  const cpu = field === "cpu"
  const unit = cpu ? "cores" : "MiB"
  const peak = segments.reduce((max, point) => cpu ? Math.max(max, point.cores) : Math.max(max, point.fromMiB, point.toMiB), 0)
  const value = segments.length ? `${peak >= 1000 ? Math.round(peak) : +peak.toPrecision(3)} ${unit}` : "Unavailable"
  const description = `${label} · ${segments.length ? "maximum " : ""}${value}`
  const chart = svg("svg", {viewBox: "0 0 1000 100", preserveAspectRatio: "none", role: "img", "aria-label": description})
  const gradient = svg("linearGradient", {id, gradientUnits: "userSpaceOnUse", x1: 0, x2: 0, y1: 95, y2: 11})
  for (const [offset, level] of [[0, "low"], [.43, "mid"], [.57, "mid"], [.78, "warm"], [1, "high"]]) {
    gradient.append(svg("stop", {offset, class: level}))
  }
  const defs = svg("defs", {})
  defs.append(gradient)
  chart.append(defs)
  const x = time => +(1000 * (time - origin) / extent).toFixed(6)
  const y = amount => +(95 - 84 * amount / (peak || 1)).toFixed(3)
  let line = "", fill = "", left
  for (const point of segments) {
    const start = x(point.start)
    const from = y(cpu ? point.cores : point.fromMiB)
    const to = y(cpu ? point.cores : point.toMiB)
    if (!point.joined) {
      if (line) fill += `V95H${left}Z`
      left = start
    }
    const part = `${point.joined ? "L" : "M"}${start} ${from}L${x(point.end)} ${to}`
    line += part
    fill += part
  }
  const paint = `url(#${id})`
  chart.append(svg("path", {class: "area", d: fill ? `${fill}V95H${left}Z` : "", fill: paint}),
    svg("path", {class: "curve", d: line, stroke: paint, "vector-effect": "non-scaling-stroke"}))
  return {chart, y, cpu, value, description}
}

function traceTrack(field, {segments, sampled, total, source}, extent) {
  const name = `${source} ${field === "cpu" ? "CPU" : "memory"}`
  const coverage = source === "Tasks" ? ` · ${sampled} of ${count(total, "attempt")} sampled` : ""
  const {chart, y, cpu, value, description} = resourceCurve(field, segments, 0, extent, `${field}Zones`, name + coverage)
  const scale = el("code", "push scale", value)
  if (segments.length && mobile()) scale.prepend("Max ")
  else if (segments.length) scale.append(el("span", "", "0"))
  const fixed = el("div", "fixed", name, scale)
  fixed.title = description
  const marker = el("i", "samplePoint")
  marker.hidden = true
  const lane = el("div", "lane metric", fixed, el("div", `plot trace ${field}`, chart, marker))
  return {lane, chart, marker, y, cpu}
}

export function ticks(total, width) {
  if (!total) return [0]
  const goal = total / Math.max(2, Math.floor(width / 65))
  const magnitude = Math.pow(10, Math.floor(Math.log10(goal)))
  const step = Math.max(1, [1, 2, 3, 5, 10].find(n => n * magnitude >= goal) * magnitude)
  return Array.from({length: Math.floor(total / step) + 1}, (_, i) => i * step)
}

export function overlapsTime(span, range) {
  if (!range) return true
  return span.startMs < range.end && (span.endMs == null || span.endMs > Math.max(range.start, span.startMs))
}

export function workerRows(nodes, range) {
  const rows = new Map()
  for (const node of nodes) {
    for (const [index, span] of node.attempts.entries()) {
      if (!Number.isInteger(span.worker) || span.worker < 1 || !overlapsTime(span, range)) continue
      if (!rows.has(span.worker)) rows.set(span.worker, {worker: span.worker, entries: []})
      rows.get(span.worker).entries.push({node, span, index})
    }
  }
  for (const {entries} of rows.values()) entries.sort((a, b) => a.span.startMs - b.span.startMs)
  return [...rows.values()].sort((a, b) => a.worker - b.worker)
}

function slider(element, label) {
  element.tabIndex = 0
  element.setAttribute("role", "slider")
  element.setAttribute("aria-label", label)
  element.dataset.focus = label
  return element
}

function sliderValue(element, min, max, value, text = duration(value)) {
  element.setAttribute("aria-valuemin", min)
  element.setAttribute("aria-valuemax", max)
  element.setAttribute("aria-valuenow", value)
  element.setAttribute("aria-valuetext", text)
}

function overviewChart(bars, total) {
  const overview = svg("svg", {viewBox: "0 0 1000 30", preserveAspectRatio: "none", "aria-hidden": true})
  const events = new Map()
  for (const {start, end} of bars) {
    events.set(start, (events.get(start) ?? 0) + 1)
    events.set(end, (events.get(end) ?? 0) - 1)
  }
  let level = 0, peak = 1
  const points = [...events.keys()].sort((a, b) => a - b).map(time => {
    level += events.get(time)
    peak = Math.max(peak, level)
    return {time, level}
  })
  const path = points.map(({time, level}) => `H${1000 * time / total}V${29 - level * 25 / peak}`).join("")
  overview.append(svg("path", {d: `M0 29${path}H1000V30H0Z`}))
  return overview
}

export function overviewGesture(handle, x, left, right) {
  const middle = (left + right) / 2
  const grab = Math.max(2, Math.min(10, (right - left) / 4))
  if (Math.abs(x - middle) <= grab) return "pan"
  if (handle) return x < middle ? "start" : "end"
  return x >= left && x <= right ? "pan" : "select"
}

export function bindTimeDrag(overview, begin, move, click, redraw, complete) {
  let drag
  const finish = (event, released) => {
    if (!drag || event.pointerId !== drag.pointerId) return
    const last = drag
    drag = null
    complete?.(last, released)
    if (last.pending && overview.isConnected) redraw()
  }
  overview.onpointerdown = event => {
    if (drag || event.button !== 0 || !event.isPrimary) return
    const state = begin(event)
    if (!state) return
    const target = state.captureTarget ?? overview
    target.setPointerCapture(event.pointerId)
    drag = {pointerId: event.pointerId, ...state}
  }
  overview.onpointermove = event => {
    if (drag && event.pointerId === drag.pointerId) move(event, drag)
  }
  overview.onpointerup = event => {
    if (!drag || event.pointerId !== drag.pointerId) return
    move(event, drag)
    if (!drag.moved) click(drag)
    finish(event, true)
  }
  overview.onpointercancel = event => finish(event, false)
  overview.onlostpointercapture = event => {
    if (!event.target || event.target === overview || !overview.hasPointerCapture(event.pointerId)) finish(event, false)
  }
  const defer = () => {
    if (!drag) return false
    drag.pending = true
    return true
  }
  defer.cancel = () => {
    if (!drag) return
    const {pointerId} = drag
    if (overview.hasPointerCapture(pointerId)) overview.releasePointerCapture(pointerId)
    finish(drag, false)
  }
  return defer
}

function deferOverviewRender() {
  const overview = $("timeOverview")
  return overview?.dataset.mode === mode && (overview.deferUpdate() || overview.closest(".timeline").deferBrush())
}

function timeControls(bars, total, onRange, onCursor) {
  const overview = el("div", "overview", overviewChart(bars, total))
  overview.id = "timeOverview"
  overview.dataset.mode = mode
  const window = slider(el("div", "timeWindow"), "Pan visible time range")
  const start = slider(el("div", "timeHandle start"), "Range start")
  const end = slider(el("div", "timeHandle end"), "Range end")
  overview.append(window, start, end)
  const control = (text, cls, label, action) => {
    const item = button(text, action, cls)
    item.setAttribute("aria-label", label)
    item.title = label
    return item
  }
  const range = () => timeWindow ?? {start: 0, end: total}
  const change = (a, b, preview = false) => {
    const next = timeRange(total, a, b)
    if (next.start === range().start && next.end === range().end) return
    timeWindow = next.start === 0 && next.end === total ? undefined : next
    onRange(next)
    if (rowFocus && !preview) focusRows(timeWindow)
  }
  const scale = factor => {
    const {start, end} = range()
    const width = (end - start) * factor
    const center = cursorMs != null && cursorMs >= start && cursorMs <= end ? cursorMs : (start + end) / 2
    change(center - width / 2, center + width / 2)
  }
  const less = control("−", "timeOut", "Zoom time out", () => scale(2))
  const reset = control("Reset", "timeReset", "Reset time range", () => {
    timeWindow = undefined
    onRange(range())
    if (rowFocus) focusRows()
  })
  const more = control("+", "timeIn", "Zoom time in", () => scale(.5))
  const tools = el("div", "timeTools", less, reset, more)
  const row = el("div", "lane navigator", tools, overview)
  const update = ({start: a, end: b}) => {
    const width = b - a
    window.style.left = `${100 * a / total}%`
    window.style.width = `${100 * width / total}%`
    const full = overview.clientWidth
    const from = full * a / total, to = full * b / total
    const startX = clamp(from - 12, 0, full - 48)
    const endX = clamp(to - 12, startX + 24, full - 24)
    for (const [handle, x, at] of [[start, startX, from], [end, endX, to]]) {
      handle.style.left = `${x}px`
      handle.style.setProperty("--grip", `${clamp(at - x - 4, 0, 16)}px`)
    }
    sliderValue(start, 0, b - 1, a)
    sliderValue(end, a + 1, total, b)
    sliderValue(window, 0, total - width, a, `${duration(a)} to ${duration(b)}`)
    window.classList.toggle("zoomed", width < total)
    reset.disabled = width === total && !rowFocus
    less.disabled = width === total
    more.disabled = width <= 1
  }
  const timeAt = clientX => {
    const rect = overview.getBoundingClientRect()
    return clamp(Math.round((clientX - rect.left) * total / rect.width), 0, total)
  }
  const begin = event => {
    const handle = event.target === start || event.target === end
    const rect = window.getBoundingClientRect()
    const type = timeWindow && !event.shiftKey ? overviewGesture(handle, event.clientX, rect.left, rect.right) :
      event.target === start ? "start" : event.target === end ? "end" : "select"
    return {type, x: event.clientX, time: timeAt(event.clientX), ...range()}
  }
  const move = (event, drag) => {
    if (!drag.moved && Math.abs(event.clientX - drag.x) < 3) return
    drag.moved = true
    const time = timeAt(event.clientX)
    const delta = time - drag.time
    if (drag.type === "start") change(clamp(drag.start + delta, 0, drag.end - 1), drag.end, true)
    else if (drag.type === "end") change(drag.start, clamp(drag.end + delta, drag.start + 1, total), true)
    else if (drag.type === "pan") change(drag.start + delta, drag.end + delta, true)
    else change(drag.time, time, true)
  }
  const click = drag => {
    if (drag.type === "start" || drag.type === "end") return
    const half = (drag.end - drag.start) / 2
    if (drag.type === "select" && timeWindow) change(drag.time - half, drag.time + half)
    onCursor(drag.time)
  }
  overview.deferUpdate = bindTimeDrag(overview, begin, move, click, render, (drag, released) => {
    if (!rowFocus || !drag.moved) return
    if (released) focusRows(timeWindow)
    else change(drag.start, drag.end, true)
  })
  overview.onkeydown = event => {
    const {start: a, end: b} = range()
    const step = event.shiftKey ? 1 : Math.max(1, Math.round((b - a) / 20))
    const delta = {ArrowLeft: -step, ArrowDown: -step, ArrowRight: step, ArrowUp: step, Home: -total, End: total}[event.key]
    if (delta == null) return
    event.preventDefault()
    event.stopPropagation()
    if (event.target === start) change(clamp(a + delta, 0, b - 1), b)
    else if (event.target === end) change(a, clamp(b + delta, a + 1, total))
    else change(a + delta, b + delta)
  }
  return {row, update}
}

export function plotTime(range, fraction) {
  return Math.round(range.start + clamp(fraction, 0, 1) * (range.end - range.start))
}

export function panTime(total, range, fraction) {
  const delta = Math.round((range.end - range.start) * fraction)
  return timeRange(total, range.start - delta, range.end - delta)
}

function timeProbe(timeline, axis, bars, tracks, {segments, source}, paint) {
  const cursor = el("div", "timeCursor")
  const bandText = el("code")
  const band = el("div", "timeBand", bandText)
  band.hidden = true
  band.setAttribute("aria-hidden", "true")
  const stamp = el("code", "timeStamp")
  const tip = $("workerTip")
  const heading = el("strong")
  const readout = el("code")
  const activity = el("span")
  const detail = el("span")
  tip.className = "timeTip"
  tip.replaceChildren(heading, readout, activity, detail)
  timeline.append(cursor, band)
  axis.append(stamp)
  slider(axis, "Timeline cursor")
  axis.setAttribute("aria-description", "Use arrows to inspect. Press Enter at each end to focus a range. Escape cancels.")
  let frame, tickBounds = []
  const dismiss = () => {
    cancelAnimationFrame(frame)
    tip.hidden = true
  }
  const label = ({node, span}) => `${node.name} ${replay(span) ? "replay" : `#${span.attempt}`}`
  const show = (time, pointerY, hovered) => {
    const {start, end} = range
    const x = (time - start) / (end - start)
    const sample = cursorSample(segments, time)
    const active = bars.filter(item => item.start <= time && (time < item.end || item.start === item.end && time === item.start))
    const text = duration(time)
    const cpu = sample ? `${+sample.cores.toFixed(3)} cores` : "Unavailable"
    const memory = sample ? `${+sample.memoryMiB.toFixed(2)} MiB` : "Unavailable"
    heading.textContent = text
    readout.textContent = `${source} CPU ${cpu} · Memory ${memory}`
    activity.textContent = active.length ? `Active: ${active.slice(0, 5).map(label).join(", ")}${active.length > 5 ? ` +${active.length - 5}` : ""}` : "No active attempts"
    detail.textContent = hovered ? `${label(hovered)} · ${hovered.node.kind ?? missing} · ${title(hovered.span.state)} · ${duration(elapsed(hovered.span))}` : ""
    sliderValue(axis, start, end, time, [text, readout.textContent, detail.textContent, activity.textContent].filter(Boolean).join(". "))
    cursor.hidden = stamp.hidden = false
    const rect = axis.getBoundingClientRect()
    const offset = x * rect.width
    cursor.style.left = `${axis.offsetLeft + Math.min(offset, rect.width - 1)}px`
    stamp.textContent = text
    const edge = $("inspector").hidden ? innerWidth : $("inspector").getBoundingClientRect().left
    const half = stamp.offsetWidth / 2
    const center = clamp(offset, half, Math.min(rect.right, edge - 6) - rect.left - half)
    stamp.style.left = `${center}px`
    for (const {tick, left, right} of tickBounds) {
      tick.style.visibility = right < center - half - 4 || left > center + half + 4 ? "" : "hidden"
    }
    for (const track of tracks) {
      track.marker.hidden = !sample
      if (!sample) continue
      track.marker.style.left = `${100 * x}%`
      track.marker.style.top = `${track.y(track.cpu ? sample.cores : sample.memoryMiB)}%`
    }
    if (pointerY == null) return dismiss()
    tip.hidden = false
    const gap = pointerY < rect.bottom + 60 ? Math.max(42, half + 10) : 14
    const right = rect.left + offset + gap
    const left = right + tip.offsetWidth < edge - 6 ? right : right - 2 * gap - tip.offsetWidth
    tip.style.left = `${clamp(left, 6, edge - tip.offsetWidth - 6)}px`
    const height = tip.offsetHeight
    let top = pointerY - height - 14
    if (top < 6) top = pointerY + 14
    if (top < rect.bottom && top + height > rect.top) top = rect.top > height + 12 ? rect.top - height - 6 : rect.bottom + 6
    tip.style.top = `${clamp(top, 6, innerHeight - height - 6)}px`
  }
  let range
  const update = next => {
    range = next
    timeline.classList.toggle("canPan", range.end - range.start < runExtent)
    const origin = axis.getBoundingClientRect().left
    tickBounds = [...axis.querySelectorAll(".tick")].map(tick => {
      const rect = tick.getBoundingClientRect()
      return {tick, left: rect.left - origin, right: rect.right - origin}
    })
    cursor.style.top = band.style.top = `${axis.offsetHeight}px`
    cursor.style.bottom = band.style.bottom = `${timeline.querySelector(".navigator").offsetHeight + 1}px`
    if (cursorMs == null || cursorMs < range.start || cursorMs > range.end) {
      cursor.hidden = stamp.hidden = true
      for (const {tick} of tickBounds) tick.style.visibility = ""
      for (const {marker} of tracks) marker.hidden = true
      sliderValue(axis, range.start, range.end, range.start)
      dismiss()
    } else show(cursorMs)
  }
  const inspectTime = (time, y = axis.getBoundingClientRect().bottom, bar) => {
    cursorMs = clamp(Math.round(time), range.start, range.end)
    show(cursorMs, y, bar)
  }
  let selection
  const preview = end => {
    const {from} = selection
    const left = Math.min(from, end), right = Math.max(from, end)
    const scale = axis.getBoundingClientRect().width / (range.end - range.start)
    selection.end = end
    band.hidden = left === right
    band.style.left = `${axis.offsetLeft + (left - range.start) * scale}px`
    band.style.width = `${(right - left) * scale}px`
    band.classList.toggle("nearStart", right - range.start < (range.end - range.start) / 2)
    bandText.textContent = `${duration(left)} to ${duration(right)}`
    dismiss()
  }
  const finish = commit => {
    const {from, end, before, pending} = selection
    selection = undefined
    band.hidden = true
    cursorMs = before
    if (commit && end != null && from !== end) {
      const next = timeRange(runExtent, from, end)
      timeWindow = next.start === 0 && next.end === runExtent ? undefined : next
      paint(next)
      focusRows(timeWindow)
    } else update(range)
    if (pending && timeline.isConnected) render()
  }
  const gestures = tracks.map(({lane}) => {
    const plot = lane.querySelector(".trace")
    const begin = event => {
      event.preventDefault()
      if (selection) timeline.cancelBrush()
      const rect = plot.getBoundingClientRect()
      const time = x => plotTime(range, (x - rect.left) / rect.width)
      const before = cursorMs
      axis.focus({preventScroll: true})
      dismiss()
      selection = {before, from: time(event.clientX)}
      return {x: event.clientX, time}
    }
    const move = (event, drag) => {
      if (!drag.moved && Math.abs(event.clientX - drag.x) < 5) return
      drag.moved = true
      cursor.hidden = stamp.hidden = true
      for (const {marker} of tracks) marker.hidden = true
      preview(drag.time(event.clientX))
    }
    const click = drag => {
      drag.point = drag.time(drag.x)
    }
    return bindTimeDrag(plot, begin, move, click, render, (drag, released) => {
      if (released && !drag.moved) {
        selection = undefined
        inspectTime(drag.point, plot.getBoundingClientRect().top)
      } else finish(released)
    })
  })
  const rows = timeline.querySelector("#taskRows")
  let draggedPointer
  rows.addEventListener("click", event => {
    if (event.detail && draggedPointer != null && (event.pointerId == null || event.pointerId === draggedPointer)) {
      event.preventDefault()
      event.stopPropagation()
    }
  }, true)
  const beginPan = event => {
    draggedPointer = undefined
    const plot = event.target.closest(".plot")
    if (!plot || !timeWindow || selection) return null
    selection = {pan: true}
    return {x: event.clientX, y: event.clientY, width: plot.getBoundingClientRect().width,
      range, captureTarget: event.target.closest(".span") ?? rows}
  }
  const pan = (event, drag) => {
    const dx = event.clientX - drag.x
    if (!drag.moved) {
      if (Math.abs(dx) < 5 || Math.abs(dx) < Math.abs(event.clientY - drag.y)) return
      rows.setPointerCapture(event.pointerId)
      drag.moved = true
      draggedPointer = event.pointerId
      timeline.classList.add("panning")
      dismiss()
    }
    const next = panTime(runExtent, drag.range, dx / drag.width)
    if (next.start === timeWindow.start) return
    timeWindow = next
    paint(next)
  }
  gestures.push(bindTimeDrag(rows, beginPan, pan, () => {}, render, (drag, released) => {
    timeline.classList.remove("panning")
    selection = undefined
    if (!drag.moved) return
    if (!released) {
      timeWindow = drag.range
      paint(timeWindow)
    } else if (rowFocus) focusRows(timeWindow)
  }))
  timeline.deferBrush = () => {
    if (selection?.keyboard) {
      selection.pending = true
      return true
    }
    return gestures.some(defer => defer())
  }
  timeline.cancelBrush = () => {
    if (!selection) return false
    if (selection.keyboard) finish(false)
    else for (const gesture of gestures) gesture.cancel()
    return true
  }
  const pointer = event => {
    const plot = event.target.closest(".plot")
    if (!plot || event.target.closest(".navigator")) return dismiss()
    const rect = plot.getBoundingClientRect()
    const time = plotTime(range, (event.clientX - rect.left) / rect.width)
    const target = event.target.closest(".span")
    inspectTime(time, event.clientY, target && bars.find(item => item.bar === target))
  }
  timeline.onpointermove = event => {
    cancelAnimationFrame(frame)
    if (selection) return
    if (!event.target.closest(".plot")) return dismiss()
    frame = requestAnimationFrame(() => {
      if (timeline.isConnected) pointer(event)
    })
  }
  timeline.onpointerdown = event => {
    if (!selection) pointer(event)
  }
  timeline.onpointerleave = event => { if (event.pointerType !== "touch") dismiss() }
  timeline.onfocusout = event => {
    dismiss()
    if (event.target === axis && selection?.keyboard) finish(false)
  }
  timeline.onfocusin = event => {
    if (returningFocus || selection || !event.target.matches(":focus-visible")) return
    const bar = bars.find(item => item.bar === event.target)
    if (bar) inspectTime((Math.max(range.start, bar.start) + Math.min(range.end, bar.end)) / 2, bar.bar.getBoundingClientRect().top, bar)
    else if (event.target === axis) inspectTime(cursorMs ?? range.start)
  }
  axis.onkeydown = event => {
    if (selection && !selection.keyboard) return
    if (event.key === "Enter" && !event.repeat) {
      event.preventDefault()
      if (selection) finish(true)
      else {
        const from = clamp(cursorMs ?? range.start, range.start, range.end)
        selection = {from, before: cursorMs, keyboard: true}
        inspectTime(from)
      }
      return
    }
    const step = event.shiftKey ? 1 : Math.max(1, Math.round((range.end - range.start) / 100))
    const time = clamp(cursorMs ?? range.start, range.start, range.end)
    const next = {ArrowLeft: time - step, ArrowRight: time + step, ArrowDown: time - step, ArrowUp: time + step, Home: range.start, End: range.end}[event.key]
    if (next == null) return
    event.preventDefault()
    event.stopPropagation()
    inspectTime(next)
    if (selection) preview(cursorMs)
  }
  timeline.onkeydown = event => {
    if (event.key !== "Escape") return
    if (timeline.cancelBrush()) return event.stopPropagation()
    if (cursor.hidden || !$("inspector").hidden) return
    event.stopPropagation()
    cursorMs = undefined
    update(range)
  }
  return {update, inspectTime}
}

function paintAxis(timeline, axis, range) {
  const width = axis.clientWidth
  const size = range.end - range.start
  const budget = Math.max(62, duration(range.end).length * 8 + 16)
  const marks = ticks(size, width * 65 / budget)
  timeline.style.setProperty("--step", `${100 * (marks[1] ?? size) / size}%`)
  const ticksLayer = axis.firstElementChild
  ticksLayer.replaceChildren(...marks.map(time => {
    const tick = el("span", "tick", time + range.start ? duration(time + range.start) : "0")
    tick.style.left = `${time / size * 100}%`
    if (time / size > .93) tick.classList.add("last")
    return tick
  }))
}

function retryChains(bars) {
  const chains = new Map()
  const entries = new Map(bars.map(item => [item.span, item]))
  const pairs = []
  for (const item of bars) {
    const prior = entries.get(item.previous)
    if (!prior || !failed(prior.span.state) || replay(item.span)) continue
    const path = accent(svg("path", {}), item.node)
    pairs.push({prior, item, path})
    for (const {bar} of [prior, item]) bar.closest(".lane").classList.add("hasRetry")
    if (!chains.has(item.node)) chains.set(item.node, new Set())
    chains.get(item.node).add(prior.bar).add(item.bar).add(path)
  }
  const updates = []
  for (const [node, elements] of chains) {
    const update = () => {
      const active = selected?.id === node.id || [...elements].some(el => el.matches(":hover, :focus-visible"))
      for (const element of elements) element.classList.toggle("chainActive", active)
    }
    for (const element of elements) {
      element.onmouseenter = element.onmouseleave = element.onfocus = element.onblur = update
    }
    updates.push(update)
  }
  return {pairs, refresh: () => updates.forEach(update => update())}
}

export function captionGeometry(start, end, range, width) {
  const scale = width / (range.end - range.start)
  const center = (start + (end - start) / 2 - Math.max(start, range.start)) * scale
  return {center, fullWidth: (end - start) * scale}
}

function paintBars(bars, waits, links, pairs, range, duplicates) {
  const width = links.getBoundingClientRect().width
  const captions = []
  for (const item of [...bars, ...waits]) {
    const {bar, start, end, span, node, caption} = item
    const visible = clipInterval(start, end, range)
    if (!visible) {
      if (bar.parentNode) {
        item.placeholder = document.createTextNode("")
        bar.replaceWith(item.placeholder)
      }
      continue
    }
    if (!bar.parentNode) item.placeholder.replaceWith(bar)
    const pixels = width * (visible.right - visible.left)
    if (span && pixels < 24) {
      const x = time => width * (time - range.start) / (range.end - range.start)
      const target = touchTarget(visible.left * width, visible.right * width, x(item.previousEnd), x(item.nextStart), width)
      bar.style.left = `${target.left}px`
      bar.style.width = `${target.width}px`
      const mark = bar.firstElementChild
      mark.style.left = `${Math.min(width - 3, visible.left * width) - target.left}px`
      mark.style.width = `${pixels}px`
    } else {
      bar.style.left = `${100 * visible.left}%`
      bar.style.width = `${100 * (visible.right - visible.left)}%`
      if (!span) continue
      bar.firstElementChild.style.left = bar.firstElementChild.style.width = ""
    }
    if (caption) {
      const {center} = captionGeometry(start, end, range, width)
      caption.style.left = `${center}px`
      if (item.captionReady) continue
      item.captionReady = true
      const fullWidth = width * (end - start) / runExtent
      caption.style.maxWidth = `${fullWidth}px`
      const phase = failed(span.state) ? span.state : item.previous ? `retry ${span.attempt - 1}` : ""
      const name = blockLabel(node, fullWidth, duplicates)
      caption.classList.remove("compact")
      if (mode === "workers") {
        caption.textContent = phase && fullWidth > 8 + 4.5 * (name.length + phase.length) ? `${name} · ${phase}` : fullWidth >= 34 ? name : ""
      } else {
        const text = `${title(phase)} · ${duration(elapsed(span))}`
        caption.textContent = fullWidth > 12 + text.length * 6 ? text : fullWidth > 10 + phase.length * 6 ? title(phase) : ""
      }
      captions.push({bar, caption, name})
    }
  }
  const clipped = ({caption}) => caption.scrollWidth > caption.clientWidth + 1
  const compact = captions.filter(clipped)
  for (const {caption} of compact) caption.classList.add("compact")
  for (const {caption, name} of compact.filter(clipped)) caption.textContent = caption.textContent === name ? "" : name
  for (const {caption} of compact.filter(clipped)) caption.textContent = ""
  for (const {bar, caption} of captions) {
    const label = bar.dataset.focus
    bar.setAttribute("aria-label", label.startsWith(caption.textContent) ? label : `${caption.textContent} · ${label}`)
  }
  const origin = links.getBoundingClientRect()
  const bounds = ({bar}) => {
    if (!bar.isConnected) return null
    const rect = bar.firstElementChild.getBoundingClientRect()
    return {left: rect.left - origin.left, right: rect.right - origin.left, bottom: rect.bottom - origin.top}
  }
  const paths = []
  for (const {prior, item, path} of pairs) {
    const d = retryConnector(bounds(prior), bounds(item))
    if (!d) continue
    path.setAttribute("d", d)
    paths.push(path)
  }
  links.replaceChildren(...paths)
}

function blockLabel(node, width, duplicates) {
  const text = duplicates.has(node.name) ? node.id : node.name
  if (text.length * 6 + 8 <= width || !node.kind) return text
  const parts = text.split(/[\s:/._-]+/)
  if (parts.length < 2) return text
  const type = node.kind.toLowerCase()
  if (parts[0].toLowerCase() === type) return text.slice(parts[0].length).replace(/^[\s:/._-]+/, "")
  if ([type, `${type}s`].includes(parts.at(-1).toLowerCase())) return text.slice(0, -parts.at(-1).length).replace(/[\s:/._-]+$/, "")
  return text
}

function waterfall(nodes, emptyMessage) {
  const timeline = el("div", "timeline")
  const axis = el("div", "plot timeAxis", el("div", "ticks"))
  const bars = [], waits = [], tracks = [], lanes = []
  const patterns = new Map()
  const names = new Set(), duplicates = new Set()
  const recordsByTask = new Map()
  const times = []
  const limit = timelineView.page.sequence
  for (const node of nodes) {
    if (names.has(node.name)) duplicates.add(node.name)
    names.add(node.name)
    const records = taskEvents(node)
    recordsByTask.set(node, records)
    for (const span of node.attempts) times.push(span.endMs ?? span.startMs)
    for (const event of records) times.push(event.elapsedMs)
  }
  const total = times.reduce((max, time) => Math.max(max, time),
    limit >= detail.sequence ? runTime(detail.run) ?? events.time : 0)
  const extent = runExtent = Math.max(runExtent, total, 1)
  const workers = mode === "workers"
  const rows = workers ? workerRows(nodes, rowFocus) : [...nodes]
    .sort((a, b) => (a.attempts[0]?.startMs ?? Infinity) - (b.attempts[0]?.startMs ?? Infinity))
    .map(node => ({task: node, entries: node.attempts.map((span, index) => ({node, span, index})).filter(({span}) => overlapsTime(span, rowFocus))}))
  const heading = `${workers ? "Workers" : "Tasks"} (${rows.length})`
  const body = el("div", "rowContent")
  const viewport = el("div", "", body)
  viewport.id = "taskRows"
  viewport.setAttribute("role", "region")
  viewport.setAttribute("aria-label", workers ? "Worker rows" : "Task rows")
  viewport.tabIndex = 0
  viewport.onscroll = () => { $("workerTip").hidden = true }
  timeline.append(el("div", "lane axis", el("div", "fixed", heading, el("span", "push", workers ? "Busy" : "Duration")), axis), viewport)
  if (emptyMessage) body.append(emptyMessage)
  else if (!rows.length) body.append(empty("No worker assignments", button("Show tasks", () => showMode("waterfall"))))
  for (const {worker, task, entries} of rows) {
    let fixed
    if (workers) {
      const busy = entries.some(({span}) => span.endMs == null) ? "Open" :
        duration(entries.reduce((total, {span}) => total + elapsed(span), 0))
      fixed = el("div", "fixed", `Worker ${worker}`, el("code", "push", busy))
      fixed.title = `Virtual worker ${worker} · ${count(entries.length, "span")} on this page · ${busy}`
    } else {
      const {wall} = metrics(task.attempts)
      const wallText = wall == null ? task.state ?? "Idle" : duration(wall)
      fixed = choice(button(el("span", "name", task.name), event => select(task, undefined, event.currentTarget), "fixed"), false, `${task.name} ${wallText} · ${task.id} · ${title(task.state)}`)
      fixed.append(" ", el("code", "push", wallText))
    }
    const plot = el("div", "plot")
    if (!entries.length) plot.append(el("span", "flag", task.state ? title(task.state) : "No execution"))
    for (const [position, {node, span, index}] of entries.entries()) {
      const records = recordsByTask.get(node)
      const retry = index > 0 && !replay(span)
      const text = replay(span) ? "Cache replay" : retry ? `Retry ${index}` : `Attempt ${span.attempt}`
      const start = span.startMs
      const last = records.findLast(event => measured(event) && event.attempt === span.attempt)
      const end = span.endMs ?? last?.elapsedMs ?? start
      const queue = records.find(event => event.kind === "queued" && (event.attempt ?? 1) === span.attempt)
      const prev = node.attempts[index - 1]
      if (!workers && !retry && queue && queue.elapsedMs < start) {
        const wait = el("span", "queue")
        waits.push({bar: wait, start: queue.elapsedMs, end: start})
        plot.append(wait)
        patterns.set("queueKey", "Queued")
      }
      const style = failed(span.state) ? "failed" : replay(span) ? "replay" : span.state === "running" ? "running" : ""
      if (style) patterns.set(style, style === "replay" ? text : title(span.state))
      if (retry) patterns.set("retry", "Retry")
      const prefix = `${node.name} · ${workers ? `Worker ${worker} · ` : ""}${node.kind || missing} · `
      const label = `${prefix}${node.id} · ${text} · ${title(span.state)} · ${duration(elapsed(span))} · ${duration(start)} to ${span.endMs == null ? "open" : duration(end)}`
      const bar = button("", event => select(node, span.attempt, event.currentTarget), `span ${style} ${retry ? "retry" : ""}`)
      const mark = el("span", "mark")
      const caption = workers || ((style === "failed" || retry) && span.endMs != null) ? el("span", "blockName") : null
      if (caption) mark.append(caption)
      bar.append(mark)
      choice(bar, false, label)
      bar.removeAttribute("title")
      bars.push({node, span, bar, start, end, caption, previous: prev,
        previousEnd: entries[position - 1]?.span.endMs ?? 0, nextStart: entries[position + 1]?.span.startMs ?? extent})
      plot.append(accent(bar, node))
    }
    const lane = el("div", workers ? "lane worker" : "lane", fixed, plot)
    lanes.push({lane, task, worker, fixed})
    body.append(lane)
  }
  const guest = (events.guest ?? []).filter(event => event.sequence <= limit)
  const usage = guest.length ? guestUtilization(guest) :
    {source: "Tasks", ...utilization(nodes, node => recordsByTask.get(node), total)}
  tracks.push(traceTrack("cpu", usage, extent), traceTrack("memory", usage, extent))
  timeline.append(...tracks.map(track => track.lane))
  const legend = $("patterns")
  legend.replaceChildren(...Array.from(patterns, ([cls, label]) => el("span", "row", el("i", `pattern ${cls}`), label)))
  if (guest.at(-1)?.kind === "guestResourceUnavailable") {
    legend.prepend(el("span", "resourceNote", "Guest telemetry unavailable"))
  } else if (guest.length && !usage.segments.length) {
    const memoryText = usage.memoryKiB == null ? "unavailable" : `${+(usage.memoryKiB / 1024).toFixed(2)} MiB`
    legend.prepend(el("span", "resourceNote", `Guest CPU unavailable · Guest memory ${memoryText}`))
  } else if (usage.total && !usage.sampled && events.sequence >= limit) {
    const finished = nodes.flatMap(node => node.attempts).filter(span => !replay(span) && span.endMs != null)
    const note = el("span", "resourceNote", "No interval samples")
    if (finished.length) {
      const {cpu, peak} = metrics(finished)
      note.append(el("span", "row", "CPU time", el("code", "", duration(cpu))),
        el("span", "row", "Peak per attempt", el("code", "", memory(peak))))
    }
    legend.prepend(note)
  } else if (usage.sampled < usage.total) {
    legend.append(el("span", "resourceNote", `${usage.sampled} of ${count(usage.total, "attempt")} sampled`))
  }
  if (!legend.childElementCount) {
    legend.append(el("span", "resourceNote", guest.length ? count(guest.length, "guest reading") : count(usage.total, "command attempt")))
  }
  const links = svg("svg", {class: "retryLink", "aria-hidden": true})
  const {pairs, refresh} = retryChains(bars)
  timeline.syncSelection = () => {
    const active = activeSpan()
    timeline.classList.toggle("inspecting", Boolean(selected))
    for (const {lane, task, worker, fixed} of lanes) {
      const same = workers ? active?.worker === worker : selected?.id === task.id
      lane.classList.toggle("selected", same)
      if (!workers) {
        lane.classList.toggle("sameTask", same)
        fixed.setAttribute("aria-pressed", same)
      }
    }
    for (const {bar, span, node} of bars) {
      const same = selected?.id === node.id
      bar.classList.toggle("sameTask", same)
      bar.setAttribute("aria-pressed", same && active?.attempt === span.attempt)
    }
    refresh()
  }
  timeline.syncSelection()
  const probe = timeProbe(timeline, axis, bars, tracks, usage, paint)
  if (!rowFocus) timelineView.overview = bars.map(({start, end}) => ({start, end}))
  const controls = timeControls(rowFocus?.saved.overview ?? bars, extent, paint, probe.inspectTime)
  body.append(links)
  timeline.append(controls.row)
  $("canvas").replaceChildren(timeline)
  function paint(range) {
    timeline.style.setProperty("--gutter", `${viewport.offsetWidth - viewport.clientWidth}px`)
    paintAxis(timeline, axis, range)
    paintBars(bars, waits, links, pairs, range, duplicates)
    for (const {chart} of tracks) {
      chart.setAttribute("viewBox", `${1000 * range.start / extent} 0 ${1000 * (range.end - range.start) / extent} 100`)
    }
    controls.update(range)
    probe.update(range)
  }
  paint(timeWindow ?? {start: 0, end: extent})
}

function metadata(node) {
  const rows = el("dl")
  const add = (field, value) => {
    value = value?.normalize() ?? null
    const item = {field, value}
    const active = filters.some(filter => filter.field === field && filter.value === value)
    const chip = button(value ?? missing, () => {
      applyFilters(active ? filters.filter(filter => term(filter) !== term(item)) : [...filters, item])
    })
    const label = `${active ? "Remove" : "Add"} filter ${field}: ${value ?? missing}`
    rows.append(el("dt", "", fields[field] ?? field), el("dd", "", choice(chip, active, label)))
  }
  for (const field of ["name", "package", "kind", "tag", "state", "cache"]) {
    if (field === "tag" && node.tags.length) for (const tag of tags(node)) add(field, tag)
    else add(field, node[field])
  }
  for (const key of labelKeys) add(`labels.${key}`, Object.hasOwn(node.labels, key) ? node.labels[key] : null)
  return rows
}

export function attemptActivity(attempts, span, records) {
  const queued = new Map()
  const last = new Map()
  const readings = []
  for (const event of records) {
    if (event.taskId !== span.taskId) continue
    const {attempt, elapsedMs} = event
    if (event.kind === "queued") queued.set(attempt, elapsedMs)
    if (measured(event)) last.set(attempt, Math.max(last.get(attempt) ?? 0, elapsedMs))
    if (event.kind === "resource" && attempt === span.attempt) readings.push(event)
  }
  const phases = []
  for (const item of attempts) {
    const {attempt, startMs: start, endMs} = item
    const wait = queued.get(attempt)
    if (wait >= 0 && wait < start) phases.push({kind: "queue", attempt, start: wait, end: start})
    const kind = replay(item) ? "replay" : attempt > 1 ? "retry" : "execution"
    const end = endMs ?? Math.max(start, last.get(attempt) ?? start)
    phases.push({kind, attempt, start, end, open: endMs == null, state: item.state})
  }
  const {segments} = utilization([{attempts: [span]}], () => readings)
  const origin = phases.reduce((min, phase) => Math.min(min, phase.start), span.startMs)
  const end = phases.reduce((max, phase) => Math.max(max, phase.end), span.startMs)
  return {phases, segments, origin, end}
}

function activityPlot(span, {segments, origin, end}) {
  const extent = end - origin
  const plot = slider(el("div", "activityPlot"), `Attempt ${span.attempt} resource readings`)
  const stamp = el("code", "push")
  const tracks = ["cpu", "memory"].map(field => {
    const label = field === "cpu" ? "CPU" : "Memory"
    const {chart, value} = resourceCurve(field, segments, origin, extent, `activity-${field}`, `Attempt ${span.attempt} ${label}`)
    const reading = el("code", "push", `Max ${value}`)
    plot.append(el("div", `activityTrack ${field}`, el("div", "row", label, reading), chart))
    return {reading, value}
  })
  const times = [...new Set(segments.flatMap(segment => [segment.start, segment.end]))]
  let index = 0
  function read(i) {
    index = clamp(i, 0, times.length - 1)
    const time = times[index]
    const point = cursorSample(segments, time)
    const cpu = `${+point.cores.toFixed(3)} cores`
    const memory = `${+point.memoryMiB.toFixed(2)} MiB`
    tracks[0].reading.textContent = cpu
    tracks[1].reading.textContent = memory
    stamp.textContent = duration(time)
    plot.style.setProperty("--probe", `${100 * (time - origin) / extent}%`)
    plot.classList.add("probing")
    sliderValue(plot, times[0], times.at(-1), time, `${duration(time)}, CPU ${cpu}, memory ${memory}`)
  }
  function reset() {
    plot.classList.remove("probing")
    stamp.textContent = ""
    for (const {reading, value} of tracks) reading.textContent = `Max ${value}`
  }
  read(0)
  reset()
  plot.onfocus = () => read(index)
  plot.onblur = reset
  plot.onkeydown = event => {
    const next = {Home: 0, End: times.length - 1, ArrowLeft: index - 1, ArrowRight: index + 1,
      ArrowUp: index + 1, ArrowDown: index - 1}[event.key]
    if (next == null) return
    event.preventDefault()
    read(next)
  }
  plot.onpointerdown = plot.onpointermove = event => {
    const bounds = plot.getBoundingClientRect()
    const time = origin + (event.clientX - bounds.left) * extent / bounds.width
    read(times.reduce((best, value, i) => Math.abs(value - time) < Math.abs(times[best] - time) ? i : best, 0))
  }
  plot.onpointerleave = () => { if (document.activeElement !== plot) reset() }
  return el("div", "activityReadings", el("div", "row muted", `Attempt ${span.attempt}`, stamp), plot)
}

function drawActivity(node, span, records) {
  const chart = $("activityChart")
  chart.replaceChildren()
  if (!span) return chart.append(el("span", "muted", "No attempt recorded."))
  const activity = attemptActivity(node.attempts, span, records)
  const {phases, segments, origin, end} = activity
  const strip = accent(el("div", "activityStrip"), node)
  strip.setAttribute("role", "list")
  strip.setAttribute("aria-label", "Recorded task phases")
  const extent = end - origin || 1
  for (const phase of phases) {
    const selected = phase.attempt === span.attempt && phase.kind !== "queue"
    const name = {queue: "Queued", replay: "Cache replay", retry: `Retry ${phase.attempt - 1}`, execution: `Attempt ${phase.attempt}`}[phase.kind]
    const label = [name, phase.kind !== "execution" && `Attempt ${phase.attempt}`, phase.state && title(phase.state), selected && "selected",
      `Start ${duration(phase.start)}`, phase.open ? (phase.end > phase.start && `Last sample ${duration(phase.end)}`) : `End ${duration(phase.end)}`]
      .filter(Boolean).join(", ")
    const bar = el("span", `phase ${phase.kind}`, el("span", "", name))
    bar.title = label
    bar.setAttribute("role", "listitem")
    bar.setAttribute("aria-label", label)
    if (selected) bar.setAttribute("aria-current", "true")
    bar.classList.toggle("failed", failed(phase.state))
    bar.style.left = `${100 * (phase.start - origin) / extent}%`
    bar.style.width = `${100 * (phase.end - phase.start) / extent}%`
    strip.append(bar)
  }
  const scale = el("div", "row muted", el("code", "", duration(origin)), "Run time")
  if (end !== origin) scale.append(el("code", "", duration(end)))
  chart.append(strip, scale)
  if (segments.length) chart.append(activityPlot(span, activity))
  else chart.append(el("div", "muted", replay(span) ? "No command measurements for replay." : "Interval measurements unavailable."))
}

function inspect(node) {
  const header = $("taskHeader")
  const box = $("facts")
  header.replaceChildren()
  box.replaceChildren()
  $("activityChart").parentElement.hidden = !node
  $("taskMetadata").parentElement.hidden = !node
  $("fingerprints").parentElement.hidden = true
  $("fingerprints").replaceChildren()
  const close = dismiss("Close inspector", closeInspector)
  if (!node) {
    $("activityChart").replaceChildren()
    $("taskMetadata").replaceChildren()
    header.style.removeProperty("--accent")
    header.append(el("h2", "", "Compare runs"), close)
    return
  }
  accent(header, node)
  const records = taskEvents(node)
  const span = activeSpan()
  header.append(el("h2", "", node.name), close)
  const actions = el("div", "row", el("code", "grow", node.id))
  if (mobile()) actions.append(button("Compare", () => historyPicker(true)))
  if (span) actions.append(button("Logs", () => showMode("logs", {task: node.id, number: span.attempt}), "framed"))
  const result = el("div", "row result", taskOutcome(span?.state ?? node.state))
  if (span && node.attempts.length > 1) {
    const dropdown = el("select")
    dropdown.setAttribute("aria-label", "Attempt")
    dropdown.dataset.focus = "Attempt"
    for (const item of node.attempts) {
      const label = replay(item) ? "Cache replay" : `Attempt ${item.attempt}${failed(item.state) ? `: ${title(item.state)}` : ""}`
      dropdown.add(new Option(label, item.attempt))
    }
    dropdown.value = span.attempt
    dropdown.onchange = () => select(node, Number(dropdown.value))
    dropdown.classList.add("push")
    result.append(dropdown)
  } else if (span && replay(span)) result.append(el("span", "push muted", "Cache replay"))
  box.append(actions, result)
  drawActivity(node, span, records)
  $("taskMetadata").replaceChildren(metadata(node))
  const stats = el("dl")
  const stat = (key, value) => stats.append(el("dt", "", key), el("dd", "", value))
  if (span) {
    const record = kind => records.find(event => event.kind === kind && event.attempt === span.attempt)
    const assigned = record("assigned")?.data
    const queued = record("queued")?.elapsedMs
    const cache = record("cache")?.data
    const previous = records.find(event => event.kind === "retry" && event.attempt === span.attempt - 1)
    const last = records.findLast(event => measured(event) && event.attempt === span.attempt)
    stat("Start", duration(span.startMs))
    if (span.worker != null) stat("Virtual worker", span.worker)
    if (span.endMs != null) stat("Duration", duration(elapsed(span)))
    else if (last) stat("Last sample", duration(last.elapsedMs))
    if (queued != null && queued <= span.startMs) stat("Queued", duration(span.startMs - queued))
    if (!replay(span)) {
      const measurement = span.endMs == null ? last?.data : span
      if (measurement) {
        stat("CPU time", duration(measurement.cpuMs))
        if (measurement.peakKiB != null) stat("Peak memory", memory(measurement.peakKiB))
        else if (measurement.memoryKiB != null) stat("Current memory", memory(measurement.memoryKiB))
      }
      if (span.exitCode != null) stat("Exit code", span.exitCode)
    }
    stat("Cache", title(span.cache))
    if (assigned) stat("Reserved", `${assigned.cpu} CPU, ${assigned.memoryMiB} MiB`)
    box.append(stats)
    if (previous) box.append(el("p", "muted", `Retry: ${previous.data.reason ?? "failed attempt"}`))
    if (span.reason && span.reason !== previous?.data.reason) box.append(el("p", failed(span.state) ? "bad" : "muted", span.reason))
    if (cache?.reason && cache.reason !== span.reason) box.append(el("p", "muted", `Cache ${span.cache}: ${cache.reason}`))
    for (const event of records) {
      if (event.kind === "warning" && event.data.reason && (event.attempt == null || event.attempt === span.attempt)) {
        box.append(el("p", "bad", `Warning: ${event.data.reason}`))
      }
    }
    for (const key of ["weak", "strong"]) {
      if (cache?.[key]) $("fingerprints").append(el("strong", "", title(key)), el("code", "", cache[key]))
    }
    $("fingerprints").parentElement.hidden = !$("fingerprints").childElementCount
  }
}

function renderPage(view) {
  const {index, page, cursors} = view
  const bar = $("page")
  bar.replaceChildren()
  if (page.sequence < detail.sequence) bar.append(button(`Event ${page.sequence} · Show latest`, resetPage))
  if (page.next != null || index) {
    const prev = button("Previous", () => loadPage(index - 1, cursors[index - 1]), "")
    prev.disabled = !index
    const next = button("Next", () => loadPage(index + 1, page.next), "")
    next.disabled = page.next == null
    bar.append(el("span", "push", `Page ${index + 1}`), prev, next)
  }
}

function renderFilterOptions() {
  const labels = [...labelKeys].sort().map(key => `labels.${key}`)
  $("fields").replaceChildren(...["id", ...Object.keys(fields), ...labels].map(key => new Option(`${key}:`, `${key}:`)))
}

function render() {
  if (deferOverviewRender()) return
  if (mode === "logs") return
  const view = timelineView
  if (!view.page) return
  const {nodes} = view.page
  const canvas = $("canvas")
  savePosition()
  const focused = document.activeElement.dataset.focus
  setInspector(Boolean(selected || (comparing && !mobile())))
  $("workerTip").hidden = true
  renderFilterOptions()
  renderPage(view)
  showFilters()
  $("patterns").replaceChildren()
  if (!nodes.length) {
    const notice = rowFocus ? empty("No tasks in this interval", button("Reset time range", () => $("canvas").querySelector(".timeReset").click())) :
      empty("No matching tasks", filters.length ? button("Clear filters", () => applyFilters([])) : "Select another run.")
    waterfall([], notice)
  } else waterfall(nodes)
  inspect(selected)
  renderComparison()
  rendered = {mode, view, index: view.index, viewport: $("taskRows") ?? canvas}
  rendered.viewport.scrollTo(0, view.top)
  if (focused) [...document.querySelectorAll("[data-focus]")].find(element => element.dataset.focus === focused)?.focus({preventScroll: true})
}

function closeCompare() {
  compareRequest?.abort()
  comparing = null
  $("comparison").hidden = true
  $("compare").textContent = "Compare"
  $("compare").prepend(icon("columns"))
}

async function compareWith(run) {
  compareRequest?.abort()
  compareRequest = new AbortController()
  const {signal} = compareRequest
  comparing = {run, task: selected?.id}
  $("compare").replaceChildren(icon("columns"), `vs #${run.id}`)
  renderComparison()
  if (!selected) return
  try {
    const page = await taskPage({query: {
      runId: run.id, snapshotVersion: detail.snapshotVersion, sequence: "latest",
      filters: [{field: "id", value: selected.id}]
    }}, signal)
    comparing.other = page.nodes[0] ?? null
  } catch (error) {
    if (signal.aborted) return
    comparing.error = error.message
  }
  renderComparison()
}

function renderComparison() {
  if (!comparing) return
  const {run, other, task, error} = comparing
  const box = $("comparison")
  box.hidden = false
  box.replaceChildren(el("div", "row", el("strong", "", "Run comparison"), dismiss("Close comparison", () => {
    closeCompare()
    render()
  })))
  if (!selected) return box.append(`Select a task to compare with run #${run.id}.`)
  if (error) return box.append(el("p", "bad", error))
  if (other === undefined) return box.append("Loading comparison…")
  if (!other) return box.append(`${task} not found in run #${run.id}.`)
  const table = el("table")
  table.append(el("tr", "", ...["Task", `#${detail.run.id}`, `#${run.id}`].map(key => el("th", "", key))))
  const values = [selected, other].map(node => {
    const {wall, cpu, peak, retries} = metrics(node.attempts)
    const measured = node.attempts.some(span => !replay(span)) && node.attempts.every(span => span.endMs != null)
    return [title(node.state), duration(wall), measured ? duration(cpu) : "N/A", measured ? memory(peak) : "N/A", retries, node.cache ?? missing]
  })
  for (const [i, label] of ["Outcome", "Duration", "CPU time", "Peak memory", "Retries", "Cache"].entries()) {
    table.append(el("tr", "", el("th", "", label), ...values.map(row => el("td", "", row[i]))))
  }
  box.append(table)
}

export function logGroups(nodes, task, number) {
  return nodes.filter(node => !task || node.id === task).flatMap(node => {
    if (!node.attempts.length && number == null) return [{node}]
    return node.attempts.filter(span => number == null || span.attempt === number).map(span => ({node, span}))
  })
}

export function logReader(run, signal, read = api) {
  const slots = Array.from({length: 4}, () => Promise.resolve())
  let next = 0
  return (span, stream, offset = 0) => {
    const slot = next++ % slots.length
    const result = slots[slot].then(async () => {
      signal.throwIfAborted()
      const params = new URLSearchParams({task: span.taskId, attempt: span.attempt, stream, offset, limit: offset ? 65536 : 16384})
      const page = await read(`${runURL(run)}/logs?${params}`, null, signal)
      signal.throwIfAborted()
      return page
    })
    slots[slot] = result.catch(() => {})
    return result
  }
}

function logBlock({node, span}, stream, read, signal, focus) {
  const group = el("section", "logBlock")
  const heading = accent(el("h2", "logHeading row", button(node.id, focus, "logName")), node)
  group.append(heading)
  if (!span) {
    heading.append(" ", el("span", "muted", "No attempts recorded"))
    return group
  }
  heading.append(" ", el("span", "", replay(span) ? "Cache replay" : `Attempt ${span.attempt}`), " ", taskOutcome(span.state))
  const streams = stream === "both" ? ["stdout", "stderr"] : [stream]
  const pending = el("small", "logNote", "Loading output…")
  group.append(pending)
  let left = streams.length
  for (const name of streams) {
    const output = el("pre")
    output.setAttribute("aria-label", `${node.id} · Attempt ${span.attempt} · ${name}`)
    const more = button(`Load more ${name}`, () => load(offset))
    const note = el("span", "bad")
    const line = el("div", `logLine ${name}`, el("code", "", name), el("div", "grow", output, note, more))
    group.append(line)
    line.hidden = more.hidden = true
    let offset = 0
    let firstRead = true
    async function load(start) {
      more.disabled = true
      note.textContent = ""
      try {
        const page = await read(span, name, start)
        if (signal.aborted) return
        if (page.text) output.append(page.text)
        line.hidden = !output.hasChildNodes()
        offset = page.next
        more.hidden = offset == null
        more.textContent = `Load more ${name}`
      } catch (error) {
        if (signal.aborted) return
        line.hidden = more.hidden = false
        note.textContent = error.status === 404 ? "Output unavailable for this attempt." : error.message
        more.textContent = `Retry ${name}`
      } finally {
        more.disabled = false
        if (firstRead) left--
        firstRead = false
      }
      if (signal.aborted || left) return
      pending.hidden = Boolean(group.querySelector(".logLine:not([hidden])"))
      if (pending.hidden) pending.textContent = ""
      else {
        pending.textContent = replay(span) ? "No saved output for this replay." :
          span.state === "running" ? "No output yet. Refresh to check again." :
          stream === "both" ? "No output recorded." : `No ${name} recorded.`
      }
    }
    load(0)
  }
  return group
}

function logSelect(id, label, options, value, change) {
  const select = el("select")
  select.id = id
  select.setAttribute("aria-label", label)
  for (const [key, text] of options) select.add(new Option(text, key))
  select.value = value ?? ""
  select.onchange = () => change(select.value)
  return select
}

async function openLogs({task = "", number, stream = "both", page, index = 0, cursors = [null], first, limit = 24, start = 0} = {}) {
  logRequest?.abort()
  logRequest = new AbortController()
  const {signal} = logRequest
  const runId = detail.run.id
  const refresh = () => openLogs({task, number, stream})
  const all = () => openLogs({stream})
  const focused = document.activeElement.closest(".logControls") && document.activeElement.id
  clearView()
  showFilters()
  message("notice", "")
  const canvas = $("canvas")
  const body = el("div", "logBody")
  const controls = el("div", "logControls")
  const reload = button("Refresh", refresh, "framed")
  reload.id = "logRefresh"
  controls.append(el("span", "row grow", "Loading task output…"), reload)
  canvas.append(controls, body)
  canvas.scrollTo(0, 0)
  try {
    const query = {runId, snapshotVersion: detail.snapshotVersion, sequence: "latest",
      filters: task ? [...filters, {field: "id", value: task}] : filters}
    page ??= await taskPage(index ? {viewId: first.viewId, cursor: cursors[index], limit} : {query, limit}, signal)
    signal.throwIfAborted()
    first ??= page
    const again = changes => openLogs({task, number, stream, page, index, cursors, first, limit, ...changes})
    const node = page.nodes.find(node => node.id === task)
    const tasks = [["", "All tasks"], ...page.nodes.map(node => [node.id, node.id])]
    const attempts = [["", "All attempts"], ...(node?.attempts ?? []).map(span =>
      [span.attempt, replay(span) ? `Replay ${span.attempt}` : `Attempt ${span.attempt}`])]
    const taskSelect = logSelect("logTask", "Log task", tasks, task, value =>
      value ? again({task: value, number: undefined}) : all())
    const attemptSelect = logSelect("logAttempt", "Log attempt", attempts, number, value =>
      again({number: value === "" ? undefined : Number(value)}))
    attemptSelect.disabled = attempts.length === 1
    const streams = [["both", "Both streams"], ["stdout", "stdout"], ["stderr", "stderr"]]
    const streamSelect = logSelect("logStream", "Log stream", streams, stream, value => again({stream: value}))
    controls.replaceChildren(taskSelect, attemptSelect, streamSelect, reload)
    if (focused) $(focused)?.focus({preventScroll: true})
    const go = i => openLogs({stream, index: i, cursors, first, limit, page: i ? undefined : first})
    const groups = logGroups(page.nodes, task, number)
    if (!groups.length) {
      const reason = task ? "Attempt unavailable" : index ? "No more tasks" : "No matching tasks"
      body.append(empty(reason, index ? button("Previous tasks", () => go(index - 1)) : task ? button("All tasks", all) :
        filters.length ? button("Clear filters", () => applyFilters([])) : "No tasks were recorded for this run."))
      return
    }
    const read = logReader(runId, signal)
    const footer = el("div", "logFooter row")
    body.after(footer)
    let offset = start
    function append() {
      for (const entry of groups.slice(offset, offset + 12)) {
        body.append(logBlock(entry, stream, read, signal, () => again({task: entry.node.id, number: entry.span?.attempt})))
      }
      offset += 12
      footer.replaceChildren()
      if (start) footer.append(button("Previous attempts", () => again({start: start - 24})))
      else if (index && !task) footer.append(button("Previous tasks", () => go(index - 1)))
      if (offset < groups.length && offset === start + 24) {
        footer.append(button("Next attempts", () => again({start: offset}), "framed push"))
      } else if (offset < groups.length) {
        footer.append(button("Load more", append, "framed push"))
      } else if (!task && taskCursor(page, index, limit, detail.taskCount) != null) {
        cursors[index + 1] = page.next
        footer.append(button("Next tasks", () => go(index + 1), "framed push"))
      }
    }
    append()
  } catch (error) {
    if (signal.aborted) return
    if (error.status === 413 && limit > 1) return openLogs({task, number, stream, limit: Math.floor(limit / 2)})
    controls.replaceChildren(el("span", "grow", "Task output"), reload)
    body.replaceChildren(empty("Could not load logs", error.message, task ? button("All tasks", all) : button("Retry", refresh)))
  }
}

let historyRuns = [], olderRuns
function updateHistory(runs, next) {
  if (runs) {
    historyRuns = runs
    olderRuns = next
  }
  const current = detail?.run
  const visible = [...historyRuns]
  if (current && !visible.some(run => run.id === current.id)) visible.unshift(current)
  const list = $("historyList")
  const options = visible.map(item => {
    const active = item.id === current?.id
    const run = active ? current : item
    const control = button(runStatus(run.state), () => switchRun(run.id), "runChoice")
    const time = date(run).split(", ")[1]
    const elapsed = runTime(run)
    control.append(el("strong", "", `Run #${run.id}`), el("code", "push", elapsed == null ? title(run.state) : duration(elapsed)),
      el("span", "when", time ?? date(run)), el("code", "push", run.revision?.slice(0, 8) || ""))
    control.title = `Run #${run.id} · ${title(run.state)} · ${date(run)}`
    control.append(el("span", "srOnly", title(run.state)))
    if (active) control.setAttribute("aria-current", "true")
    return control
  })
  if (olderRuns != null) options.push(button("All runs", () => historyPicker()))
  const focused = document.activeElement
  list.replaceChildren(...options)
  options.find(option => option.title && option.title === focused.title)?.focus({preventScroll: true})
}

async function historyPicker(compare = false, before = null) {
  pickerRequest?.abort()
  pickerRequest = new AbortController()
  const {signal} = pickerRequest
  const picker = $("picker")
  const list = $("choices")
  $("pickerTitle").textContent = compare ? "Compare with run" : "Select run"
  if (!before) list.replaceChildren()
  if (!picker.open) picker.showModal()
  $("older").hidden = true
  message("historyMessage", "")
  const params = new URLSearchParams({limit: 25})
  if (before) params.set("before", before)
  try {
    const {runs, next} = await api(`/api/runs?${params}`, null, signal)
    signal.throwIfAborted()
    for (const run of runs) {
      const option = button(runStatus(run.state), () => {
        picker.close()
        if (compare) {
          compareWith(run)
          if (!selected && !mobile()) render()
          if (selected) $("comparison").scrollIntoView({block: "nearest"})
        }
        else switchRun(run.id)
      }, "runChoice")
      option.disabled = run.id === detail?.run.id
      option.append(el("strong", "", `#${run.id}`), el("span", "muted", date(run)), el("code", "muted", run.revision?.slice(0, 8) || ""),
        el("span", "push", `${title(run.state)}${runTime(run) == null ? "" : ` · ${duration(runTime(run))}`}`))
      list.append(option)
    }
    if (!list.children.length) list.append(empty("No runs yet"))
    $("older").hidden = next == null
    $("older").onclick = () => historyPicker(compare, next)
  } catch (error) {
    if (!signal.aborted) message("historyMessage", error.message)
  }
}

function bindCanvas() {
  const canvas = $("canvas")
  canvas.onkeydown = event => {
    if (mode === "logs" || !event.key.startsWith("Arrow")) return
    const selector = mode === "workers" ? ".span:not([hidden])" : "button.fixed"
    const buttons = [...canvas.querySelectorAll(selector)]
    if (!buttons.length) return
    const first = buttons.find(element => element.getAttribute("aria-pressed") === "true") ?? buttons[0]
    const current = event.target.closest(selector)
    if (!current && event.target !== canvas) return
    const horizontal = event.key === "ArrowLeft" || event.key === "ArrowRight"
    if (horizontal && mode === "waterfall") return
    event.preventDefault()
    if (!current) return first.focus()
    const sign = ["ArrowLeft", "ArrowUp"].includes(event.key) ? -1 : 1
    const position = current.getBoundingClientRect()
    let distance = Infinity, next
    for (const button of buttons) {
      const point = button.getBoundingClientRect()
      const dx = point.left - position.left, dy = point.top - position.top
      const forward = sign * (horizontal ? dx : dy)
      const score = forward + 2 * Math.abs(horizontal ? dy : dx)
      if (forward > 0 && score < distance) {
        distance = score
        next = button
      }
    }
    next?.focus()
  }
}

function start() {
  for (const image of document.querySelectorAll("svg:not([hidden])")) image.setAttribute("viewBox", "0 0 24 24")
  for (const control of $("projectNav").children) {
    control.onclick = () => {
      if (projectPage !== control.dataset.page) showProject(control.dataset.page)
    }
  }
  $("runs").onclick = () => historyPicker()
  $("picker").onclose = () => pickerRequest?.abort()
  $("compare").onclick = () => historyPicker(true)
  $("refresh").onclick = refresh
  $("waterfall").onclick = () => showMode("waterfall")
  $("workers").onclick = () => showMode("workers")
  $("logs").onclick = () => showMode("logs")
  $("terms").oninput = () => { $("clear").hidden = !filters.length && !$("terms").value }
  $("clear").onclick = () => {
    $("clear").blur()
    applyFilters([])
  }
  $("search").onsubmit = event => {
    event.preventDefault()
    try {
      applyFilters(parseFilters($("terms").value))
      $("terms").blur()
    } catch (error) {
      message("notice", error.message)
    }
  }
  document.addEventListener("keydown", event => {
    if (projectPage !== "runs") return
    if (event.key === "Escape" && !$("picker").open) {
      if ($("canvas").querySelector(".timeline")?.cancelBrush()) return
      if (event.target === $("terms")) $("terms").blur()
      else if (mode === "logs") showMode(timelineMode)
      else if (!$("inspector").hidden || selected) closeInspector()
    }
    if (event.key === "/" && !event.target.closest("input, select, dialog") && detail && !$("visual").inert) {
      event.preventDefault()
      $("terms").focus()
    }
  })
  let previousWidth
  new ResizeObserver(([entry]) => {
    const width = entry.contentRect.width
    if (width && width !== previousWidth && activeViewport()) {
      previousWidth = width
      render()
    }
  }).observe($("canvas"))
  bindCanvas()
  renderFilterOptions()
  switchRun()
}

if (typeof document !== "undefined") start()
