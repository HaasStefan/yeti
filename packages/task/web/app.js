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
    const error = Error(reply.message || `Request failed (${response.status}).`)
    error.status = response.status
    throw error
  }
  return reply.data
}

async function graphRequest(params, signal) {
  const requestId = crypto.randomUUID()
  const cancel = () => api("/api/cancel", {requestId}).catch(() => {})
  signal.addEventListener("abort", cancel, {once: true})
  try {
    const result = await api("/api/graph", {requestId, limit: 100, ...params}, signal)
    signal.throwIfAborted()
    if (result.requestId !== requestId) throw Error("Graph request changed. Refresh the view.")
    return result
  } finally {
    signal.removeEventListener("abort", cancel)
  }
}

const fresh = () => ({index: 0, cursors: [null], left: 0, top: 0, zoom: 1, limit: 100})
const views = {waterfall: fresh(), graph: fresh()}
let mode = "waterfall"
let timelineMode = "waterfall"
let timeWindow, cursorMs
let runExtent = 0
let filters = []
let branches = {expanded: [], collapsed: []}
let scope = {}
let detail, events, selected, attempt, pollTimer, request, session
let comparing, compareRequest, logRequest, pickerRequest
let rendered
let minimized = false
let labelKeys = new Set()
const viewKey = () => mode === "graph" ? "graph" : "waterfall"
const current = () => views[viewKey()]
const activeSpan = () => selected?.attempts.find(span => span.attempt === attempt) ?? selected?.attempts.at(-1)
const taskEvents = node => (events.tasks.get(node.id) ?? []).filter(event => event.sequence <= current().page.sequence)
const activeTerms = () => filters.map(term).join(" ")
const mobile = () => matchMedia("(max-width: 760px)").matches

function buildQuery() {
  const query = {runId: detail.run.id, snapshotVersion: detail.snapshotVersion, sequence: "latest", filters}
  if (mode === "graph") Object.assign(query, scope, branches)
  if (mode !== "graph" && current().target) query.filters = [...filters, {field: "id", value: current().target}]
  return query
}

function updateRun() {
  const {run, taskCount} = detail
  document.title = `Run ${run.id} · ${run.project} · Yeti Task`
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
  for (const item of document.querySelectorAll("#rail, header, .tools, #filters, #visual")) item.inert = open && mobile()
}

function clearView() {
  rendered = undefined
  for (const id of ["canvas", "page", "connections", "patterns", "scope"]) $(id).replaceChildren()
  setInspector(false)
  $("workerTip").hidden = true
}

function switchRun(id) {
  session?.abort()
  request?.abort()
  request = null
  clearTimeout(pollTimer)
  session = new AbortController()
  detail = selected = attempt = undefined
  timeWindow = cursorMs = undefined
  runExtent = 0
  minimized = false
  events = {sequence: 0, time: 0, tasks: new Map()}
  labelKeys = new Set()
  views.waterfall = fresh()
  views.graph = fresh()
  resetScope()
  if (mode === "graph") $("direction").value = "all"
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
      } else if (!request && (!current().page || (changed && !current().page.next && !current().index))) loadPage()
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
  const view = current()
  const {signal} = controller
  message("notice", "")
  $("canvas").setAttribute("aria-busy", "true")
  if (!activeViewport()) {
    clearView()
    $("canvas").append(empty("Loading tasks…"))
  }
  try {
    const params = cursor == null ? {query: buildQuery()} : {viewId: view.page.viewId, cursor}
    const page = index === 0 && view.index > 0 ? view.first :
      await graphRequest({...params, limit: view.limit}, signal)
    signal.throwIfAborted()
    if (cursor != null && page.viewId !== view.page.viewId) throw Error("The graph view changed. Refresh the query.")
    if (mode !== "graph") {
      if (index > view.index && !page.nodes.length) {
        view.page.next = null
        renderPage(view)
        return
      }
      page.next = taskCursor(page, index, view.limit, detail.taskCount)
    }
    if (!index) view.first = page
    view.page = page
    view.cursors[index] = cursor
    if (view.index !== index) view.left = view.top = view.otherTop = 0
    view.index = index
    for (const node of page.nodes) for (const key of Object.keys(node.labels)) labelKeys.add(key)
    restoreSelection(view)
    render()
  } catch (error) {
    if (signal.aborted) return
    if (error.status === 409 && cursor != null) return resetPage()
    if (error.status === 413 && view.limit > 1) {
      views[viewKey()] = {...fresh(), target: view.target, limit: Math.floor(view.limit / 2)}
      return loadPage()
    }
    message("notice", `${error.message} `)
    $("notice").append(button("Retry query", resetPage))
    if (!activeViewport()) $("canvas").replaceChildren(empty("Could not load tasks"))
  } finally {
    if (request === controller) {
      request = null
      $("canvas").setAttribute("aria-busy", "false")
    }
  }
}

function resetPage() {
  const {target, zoom} = current()
  views[viewKey()] = {...fresh(), target, zoom}
  loadPage()
}

export function viewportFor(rendered, mode, view) {
  if (rendered?.mode === mode && rendered.view === view && rendered.index === view.index) return rendered.viewport
}

const activeViewport = () => viewportFor(rendered, mode, current())

function savePosition() {
  const viewport = activeViewport()
  if (!viewport) return
  current().left = viewport.scrollLeft
  current().top = viewport.scrollTop
}

function showMode(next, focus) {
  if (next !== mode) {
    if (mode === "logs") {
      logRequest?.abort()
      logRequest = null
    } else if (activeViewport()) {
      current().selection = selected?.id
      current().attempt = attempt
      savePosition()
    }
    request?.abort()
    request = null
    $("canvas").setAttribute("aria-busy", "false")
    mode = next
    if (mode !== "graph" && mode !== "logs" && timelineMode !== mode) {
      timelineMode = mode
      const view = current()
      const top = view.top
      view.top = view.otherTop ?? 0
      view.otherTop = top
    }
  }
  for (const id of ["waterfall", "workers", "logs"]) $(id).setAttribute("aria-pressed", id === mode)
  $("compare").hidden = mode === "logs"
  $("graphTools").hidden = mode !== "graph"
  $("backTimeline").title = `Back to ${title(timelineMode)}`
  $("backTimeline").setAttribute("aria-label", $("backTimeline").title)
  $("canvas").classList.toggle("graph", mode === "graph")
  $("canvas").classList.toggle("logs", mode === "logs")
  if (mode === "logs") {
    $("canvas").setAttribute("aria-label", "Yeti Task command output")
    return openLogs(focus)
  }
  $("canvas").setAttribute("aria-label", mode === "graph" ? "Task graph. Drag background to pan. Use arrow keys between nodes." :
    mode === "workers" ? "Virtual worker waterfall" : "Task waterfall")
  if (mode === "graph" && !Object.keys(scope).length) scopeFromInputs()
  const view = current()
  if (!view.page || (!view.index && !view.page.next && view.page.sequence < detail.sequence)) return loadPage()
  message("notice", "")
  restoreSelection(view)
  render()
}

function select(node, number) {
  const changed = selected?.id !== node.id
  const opening = $("inspector").hidden
  minimized = false
  if (!changed && number == null) number = attempt
  selected = node
  attempt = number
  current().selection = node.id
  current().attempt = number
  if (comparing && comparing.task !== node.id) compareWith(comparing.run)
  render()
  if (changed) $("taskBody").scrollTop = 0
  if (mode === "graph") revealSelection()
  if (mobile() && opening) $("taskHeader").querySelector("button").focus({preventScroll: true})
}

function revealSelection() {
  $("canvas").querySelector('[aria-pressed="true"]')?.scrollIntoView({block: "nearest", inline: "nearest"})
}

function closeInspector() {
  const active = $("canvas").querySelector('[aria-pressed="true"]')?.dataset.focus
  closeCompare()
  selected = attempt = undefined
  for (const view of Object.values(views)) view.selection = view.attempt = undefined
  render()
  const target = [...$("canvas").querySelectorAll("[data-focus]")].find(item => item.dataset.focus === active)
  if (target) target.focus()
  else $("canvas").focus()
}

function applyFilters(next) {
  filters = next
  for (const filter of filters) if (filter.field.startsWith("labels.")) labelKeys.add(filter.field.slice(7))
  $("terms").value = activeTerms()
  $("clear").hidden = !filters.length
  views.graph = fresh()
  views.waterfall = fresh()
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
  if (mode !== "logs" && current().target) chips.append(button(`Clear focus on ${current().target}`, () => {
    delete current().target
    resetPage()
  }, "tag"))
}

function resetScope() {
  scope = {}
  branches = {expanded: [], collapsed: []}
  $("anchors").reset()
  $("direction").disabled = false
}

function scopeFromInputs() {
  const direction = $("direction").value
  const from = $("from").value.trim()
  const to = $("to").value.trim()
  scope = {depth: $("depth").valueAsNumber}
  if (from) scope.from = from
  if (to) scope.to = to
  if (!from && !to && direction !== "all" && selected) Object.assign(scope, {selected: selected.id, direction})
  $("direction").disabled = Boolean(from || to)
}

function queryGraph() {
  if (!$("anchors").reportValidity()) return
  $("paths").open = false
  scopeFromInputs()
  branches = {expanded: [], collapsed: []}
  views.graph = fresh()
  showMode("graph")
}

function focusGraph(direction, id = selected.id) {
  minimized = mobile()
  resetScope()
  $("direction").value = direction
  if (direction !== "both") $("depth").value = 1
  scope = {selected: id, direction, depth: $("depth").valueAsNumber}
  views.graph = fresh()
  return showMode("graph")
}

function changeDepth(step) {
  $("depth").stepUp(step)
  if (!$("anchors").reportValidity()) return
  if ($("paths").open) return
  scope.depth = $("depth").valueAsNumber
  resetPage()
}

function toggleBranch(taskId, direction, action) {
  const matches = pair => pair.taskId === taskId && pair.direction === direction
  const active = branches[action].some(matches)
  for (const key of Object.keys(branches)) branches[key] = branches[key].filter(pair => !matches(pair))
  if (!active) branches[action].push({taskId, direction})
  resetPage()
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
  const min = Math.max(0, previous)
  const max = Math.min(width, next) - 24
  const centered = (left + right - 24) / 2
  return min <= max ? clamp(centered, min, max) : clamp(centered, 0, width - 24)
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

function traceTrack(field, {segments, sampled, total, source}, extent) {
  const cpu = field === "cpu"
  const name = `${source} ${cpu ? "CPU" : "memory"}`
  const unit = cpu ? "cores" : "MiB"
  const peak = segments.reduce((max, point) => cpu ? Math.max(max, point.cores) : Math.max(max, point.fromMiB, point.toMiB), 0)
  const value = `${peak >= 1000 ? Math.round(peak) : +peak.toPrecision(3)} ${unit}`
  const scale = el("code", "push scale", value)
  if (mobile()) scale.prepend("Max ")
  else scale.append(el("span", "", "0"))
  const fixed = el("div", "fixed", name, scale)
  const coverage = source === "Tasks" ? ` · ${sampled} of ${count(total, "attempt")} sampled` : ""
  const description = `${name}${coverage} · maximum ${value}`
  fixed.title = description
  const chart = svg("svg", {viewBox: "0 0 1000 100", preserveAspectRatio: "none", role: "img", "aria-label": description})
  const gradient = svg("linearGradient", {id: `${field}Zones`, gradientUnits: "userSpaceOnUse", x1: 0, x2: 0, y1: 95, y2: 11})
  for (const [offset, level] of [[0, "low"], [.43, "mid"], [.57, "mid"], [.78, "warm"], [1, "high"]]) {
    gradient.append(svg("stop", {offset, class: level}))
  }
  const defs = svg("defs", {})
  defs.append(gradient)
  chart.append(defs)
  const x = time => +(1000 * time / extent).toFixed(6)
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
  const paint = `url(#${field}Zones)`
  chart.append(svg("path", {class: "area", d: `${fill}V95H${left}Z`, fill: paint}),
    svg("path", {class: "curve", d: line, stroke: paint, "vector-effect": "non-scaling-stroke"}))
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

export function workerRows(nodes) {
  const rows = new Map()
  for (const node of nodes) {
    for (const [index, span] of node.attempts.entries()) {
      if (!Number.isInteger(span.worker) || span.worker < 1) continue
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

export function bindTimeDrag(overview, begin, move, click, redraw) {
  let drag
  const finish = event => {
    if (!drag || event.pointerId !== drag.pointerId) return
    const pending = drag.pending
    drag = null
    if (pending && overview.isConnected) redraw()
  }
  overview.onpointerdown = event => {
    if (drag || event.button !== 0 || !event.isPrimary) return
    overview.setPointerCapture(event.pointerId)
    drag = {pointerId: event.pointerId, ...begin(event)}
  }
  overview.onpointermove = event => {
    if (drag && event.pointerId === drag.pointerId) move(event, drag)
  }
  overview.onpointerup = event => {
    if (!drag || event.pointerId !== drag.pointerId) return
    move(event, drag)
    if (!drag.moved) click(drag)
    finish(event)
  }
  overview.onpointercancel = overview.onlostpointercapture = finish
  return () => {
    if (!drag) return false
    drag.pending = true
    return true
  }
}

function deferOverviewRender() {
  const overview = $("timeOverview")
  return overview?.dataset.mode === mode && overview.deferUpdate()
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
  const change = (a, b) => {
    const next = timeRange(total, a, b)
    if (next.start === range().start && next.end === range().end) return
    timeWindow = next.start === 0 && next.end === total ? undefined : next
    onRange(next)
  }
  const scale = factor => {
    const {start, end} = range()
    const width = (end - start) * factor
    const center = cursorMs != null && cursorMs >= start && cursorMs <= end ? cursorMs : (start + end) / 2
    change(center - width / 2, center + width / 2)
  }
  const less = control("−", "timeOut", "Zoom time out", () => scale(2))
  const reset = control("Reset", "timeReset", "Reset time range", () => change(0, total))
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
    reset.disabled = less.disabled = width === total
    more.disabled = width <= 1
  }
  const timeAt = clientX => {
    const rect = overview.getBoundingClientRect()
    return clamp(Math.round((clientX - rect.left) * total / rect.width), 0, total)
  }
  const begin = event => {
    const type = event.target === start ? "start" : event.target === end ? "end" :
      event.target === window && timeWindow && !event.shiftKey ? "pan" : "select"
    return {type, x: event.clientX, time: timeAt(event.clientX), ...range()}
  }
  const move = (event, drag) => {
    if (!drag.moved && Math.abs(event.clientX - drag.x) < 3) return
    drag.moved = true
    const time = timeAt(event.clientX)
    const delta = time - drag.time
    if (drag.type === "start") change(clamp(drag.start + delta, 0, drag.end - 1), drag.end)
    else if (drag.type === "end") change(drag.start, clamp(drag.end + delta, drag.start + 1, total))
    else if (drag.type === "pan") change(drag.start + delta, drag.end + delta)
    else change(drag.time, time)
  }
  const click = drag => {
    if (drag.type === "start" || drag.type === "end") return
    const half = (drag.end - drag.start) / 2
    if (drag.type === "select" && timeWindow) change(drag.time - half, drag.time + half)
    onCursor(drag.time)
  }
  overview.deferUpdate = bindTimeDrag(overview, begin, move, click, render)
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

function timeProbe(timeline, axis, bars, tracks, {segments, source}) {
  const cursor = el("div", "timeCursor")
  const stamp = el("code", "timeStamp")
  const tip = $("workerTip")
  const heading = el("strong")
  const readout = el("code")
  const activity = el("span")
  const detail = el("span")
  tip.className = "timeTip"
  tip.replaceChildren(heading, readout, activity, detail)
  timeline.append(cursor)
  axis.append(stamp)
  slider(axis, "Timeline cursor")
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
    const half = stamp.offsetWidth / 2
    const center = clamp(offset, half, rect.width - half)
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
    const left = right + tip.offsetWidth < innerWidth - 6 ? right : right - 2 * gap - tip.offsetWidth
    tip.style.left = `${clamp(left, 6, innerWidth - tip.offsetWidth - 6)}px`
    const height = tip.offsetHeight
    let top = pointerY - height - 14
    if (top < 6) top = pointerY + 14
    if (top < rect.bottom && top + height > rect.top) top = rect.top > height + 12 ? rect.top - height - 6 : rect.bottom + 6
    tip.style.top = `${clamp(top, 6, innerHeight - height - 6)}px`
  }
  let range
  const update = next => {
    range = next
    const origin = axis.getBoundingClientRect().left
    tickBounds = [...axis.querySelectorAll(".tick")].map(tick => {
      const rect = tick.getBoundingClientRect()
      return {tick, left: rect.left - origin, right: rect.right - origin}
    })
    cursor.style.top = `${axis.offsetHeight}px`
    cursor.style.bottom = `${timeline.querySelector(".navigator").offsetHeight + 1}px`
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
  const pointer = event => {
    const plot = event.target.closest(".plot")
    if (!plot || event.target.closest(".navigator")) return dismiss()
    const rect = plot.getBoundingClientRect()
    const time = range.start + (event.clientX - rect.left) * (range.end - range.start) / rect.width
    const target = event.target.closest(".span")
    inspectTime(time, event.clientY, target && bars.find(item => item.bar === target))
  }
  timeline.onpointermove = event => {
    cancelAnimationFrame(frame)
    if (!event.target.closest(".plot")) return dismiss()
    frame = requestAnimationFrame(() => {
      if (timeline.isConnected) pointer(event)
    })
  }
  timeline.onpointerdown = pointer
  timeline.onpointerleave = event => { if (event.pointerType !== "touch") dismiss() }
  timeline.onfocusout = dismiss
  timeline.onfocusin = event => {
    if (!event.target.matches(":focus-visible")) return
    const bar = bars.find(item => item.bar === event.target)
    if (bar) inspectTime((Math.max(range.start, bar.start) + Math.min(range.end, bar.end)) / 2, bar.bar.getBoundingClientRect().top, bar)
    else if (event.target === axis) inspectTime(cursorMs ?? range.start)
  }
  axis.onkeydown = event => {
    const step = event.shiftKey ? 1 : Math.max(1, Math.round((range.end - range.start) / 100))
    const time = clamp(cursorMs ?? range.start, range.start, range.end)
    const next = {ArrowLeft: time - step, ArrowRight: time + step, ArrowDown: time - step, ArrowUp: time + step, Home: range.start, End: range.end}[event.key]
    if (next == null) return
    event.preventDefault()
    event.stopPropagation()
    inspectTime(next)
  }
  timeline.onkeydown = event => {
    if (event.key !== "Escape" || cursor.hidden) return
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
  for (const [node, elements] of chains) {
    const update = () => {
      const active = selected?.id === node.id || [...elements].some(el => el.matches(":hover, :focus-visible"))
      for (const element of elements) element.classList.toggle("chainActive", active)
    }
    for (const element of elements) {
      element.onmouseenter = element.onmouseleave = element.onfocus = element.onblur = update
    }
    update()
  }
  return pairs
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
      const left = touchTarget(visible.left * width, visible.right * width, x(item.previousEnd), x(item.nextStart), width)
      bar.style.left = `${left}px`
      bar.style.width = "24px"
      const mark = bar.firstElementChild
      mark.style.left = `${Math.min(width - 3, visible.left * width) - left}px`
      mark.style.width = `${pixels}px`
    } else {
      bar.style.left = `${100 * visible.left}%`
      bar.style.width = `${100 * (visible.right - visible.left)}%`
      if (!span) continue
      bar.firstElementChild.style.left = bar.firstElementChild.style.width = ""
    }
    if (caption) {
      const phase = failed(span.state) ? span.state : item.previous ? `retry ${span.attempt - 1}` : ""
      const name = blockLabel(node, pixels, duplicates)
      caption.classList.remove("compact")
      if (mode === "workers") {
        caption.textContent = phase && pixels > 8 + 4.5 * (name.length + phase.length) ? `${name} · ${phase}` : pixels >= 34 ? name : ""
      } else {
        const text = `${title(phase)} · ${duration(elapsed(span))}`
        caption.textContent = pixels > 12 + text.length * 6 ? text : pixels > 10 + phase.length * 6 ? title(phase) : ""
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
  const bars = [], waits = [], tracks = []
  const patterns = new Map()
  const names = new Set(), duplicates = new Set()
  const recordsByTask = new Map()
  const times = []
  const limit = current().page.sequence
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
  const rows = workers ? workerRows(nodes) : [...nodes]
    .sort((a, b) => (a.attempts[0]?.startMs ?? Infinity) - (b.attempts[0]?.startMs ?? Infinity))
    .map(node => ({task: node, entries: node.attempts.map((span, index) => ({node, span, index}))}))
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
    const active = workers ? activeSpan()?.worker === worker : selected?.id === task.id
    let fixed
    if (workers) {
      const busy = entries.some(({span}) => span.endMs == null) ? "Open" :
        duration(entries.reduce((total, {span}) => total + elapsed(span), 0))
      fixed = el("div", "fixed", `Worker ${worker}`, el("code", "push", busy))
      fixed.title = `Virtual worker ${worker} · ${count(entries.length, "span")} on this page · ${busy}`
    } else {
      const {wall} = metrics(task.attempts)
      const wallText = wall == null ? task.state ?? "Idle" : duration(wall)
      fixed = choice(button(el("span", "name", task.name), () => select(task), "fixed"), active, `${task.name} ${wallText} · ${task.id} · ${title(task.state)}`)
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
      const bar = button("", () => select(node, span.attempt), `span ${style} ${retry ? "retry" : ""}`)
      const mark = el("span", "mark")
      const caption = workers || ((style === "failed" || retry) && span.endMs != null) ? el("span", "blockName") : null
      if (caption) mark.append(caption)
      bar.append(mark)
      choice(bar, selected?.id === node.id && activeSpan()?.attempt === span.attempt, label)
      bar.removeAttribute("title")
      bars.push({node, span, bar, start, end, caption, previous: prev,
        previousEnd: entries[position - 1]?.span.endMs ?? 0, nextStart: entries[position + 1]?.span.startMs ?? extent})
      plot.append(accent(bar, node))
    }
    body.append(el("div", `lane${workers ? " worker" : ""}${active ? " selected" : ""}`, fixed, plot))
  }
  const guest = (events.guest ?? []).filter(event => event.sequence <= limit)
  const usage = guest.length ? guestUtilization(guest) :
    {source: "Tasks", ...utilization(nodes, node => recordsByTask.get(node), total)}
  if (usage.segments.length && (usage.source === "Guest" || usage.sampled || !usage.total)) {
    tracks.push(traceTrack("cpu", usage, extent), traceTrack("memory", usage, extent))
    timeline.append(...tracks.map(track => track.lane))
    if (guest.at(-1)?.kind === "guestResourceUnavailable") timeline.append(el("div", "resourceNote", "Guest telemetry unavailable after the last reading"))
    if (usage.sampled < usage.total) timeline.append(el("div", "resourceNote", `${usage.sampled} of ${count(usage.total, "attempt")} sampled`))
  } else if (usage.source === "Guest") {
    const memoryText = usage.memoryKiB == null ? "unavailable" : `${+(usage.memoryKiB / 1024).toFixed(2)} MiB`
    timeline.append(el("div", "resourceNote", `Guest CPU unavailable · Guest memory ${memoryText}`))
  } else if (usage.total && events.sequence >= limit) {
    const finished = nodes.flatMap(node => node.attempts).filter(span => !replay(span) && span.endMs != null)
    const note = el("div", "resourceNote", "No interval samples")
    if (finished.length) {
      const {cpu, peak} = metrics(finished)
      note.append(el("span", "row", "CPU time", el("code", "", duration(cpu))),
        el("span", "row", "Peak per attempt", el("code", "", memory(peak))))
    }
    timeline.append(note)
  }
  $("patterns").replaceChildren(...Array.from(patterns, ([cls, label]) => el("span", "row", el("i", `pattern ${cls}`), label)))
  const links = svg("svg", {class: "retryLink", "aria-hidden": true})
  const pairs = retryChains(bars)
  const probe = timeProbe(timeline, axis, bars, tracks, usage)
  const controls = timeControls(bars, extent, paint, probe.inspectTime)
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

export function layout(nodes, available = 960, nodeHeight = 68) {
  const ranks = new Map()
  for (const node of nodes) {
    if (!ranks.has(node.rank)) ranks.set(node.rank, [])
    ranks.get(node.rank).push(node)
  }
  const rows = Math.max(...Array.from(ranks.values(), group => group.length))
  const positions = new Map()
  const columns = [...ranks.keys()].sort((a, b) => a - b)
  const vertical = available < 600
  const pad = vertical ? 8 : 22
  const gap = vertical ? 12 : 42
  const across = vertical ? rows : columns.length
  const w = Math.max(135, Math.min(180, Math.floor((available - 2 * pad - (across - 1) * gap) / across)))
  const h = nodeHeight
  const dx = w + gap
  const dy = h + (vertical ? 38 : 22)
  for (const [column, rank] of columns.entries()) {
    const group = ranks.get(rank)
    for (const [row, node] of group.entries()) {
      const lane = row + (rows - group.length) / 2
      positions.set(node.id, {x: pad + dx * (vertical ? lane : column), y: pad + dy * (vertical ? column : lane)})
    }
  }
  return {positions, vertical, w, h, width: (across - 1) * dx + w + pad * 2, height: ((vertical ? columns.length : rows) - 1) * dy + h + pad * 2}
}

function wires(edges, {positions, w, h, vertical}) {
  const layer = svg("svg", {class: "wires", "aria-hidden": true})
  const offscreen = []
  const point = (x, y) => vertical ? `${y} ${x}` : `${x} ${y}`
  for (const {from, to} of edges) {
    const left = positions.get(from)
    const right = positions.get(to)
    if (!left || !right) {
      offscreen.push(el("code", "", `${from} to ${to}`))
      continue
    }
    const active = selected?.id === from || selected?.id === to
    const x = vertical ? left.y + h : left.x + w
    const y = vertical ? left.x + w / 2 : left.y + h / 2
    const u = (vertical ? right.y : right.x) - 3
    const v = vertical ? right.x + w / 2 : right.y + h / 2
    const mid = (x + u) / 2
    const path = u - x < 50
      ? `M${point(x, y)} C${point(mid, y)} ${point(mid, v)} ${point(u, v)}`
      : `M${point(x, y)} Q${point(x+16, y)} ${point(x+16, y-12)} L${point(x+16, 4)} L${point(u-16, 4)} L${point(u-16, v-12)} Q${point(u-16, v)} ${point(u, v)}`
    const line = svg("path", {d: `${path} m${point(-4,-3)} l${point(4,3)} ${point(-4,3)}`, class: active ? "active" : ""})
    if (active) layer.append(line)
    else layer.prepend(line)
  }
  if (offscreen.length) $("connections").append(el("details", "", el("summary", "", `${count(offscreen.length, "connection")} across pages`), el("div", "wrap", ...offscreen)))
  return layer
}

function graph(nodes, edges) {
  const available = $("canvas").clientWidth
  const {w} = layout(nodes, available)
  const drawing = el("div", "drawing")
  for (const node of nodes) {
    const {wall, retries} = metrics(node.attempts)
    const cached = node.cache === "hit" && node.state === "succeeded"
    const outcome = cached ? "Cache replay" : title(node.state ?? "idle")
    const name = el("span", "nodeTitle", node.name)
    const tile = button(name, () => select(node), "node")
    const kind = `${node.package ?? missing} / ${node.kind ?? missing}`
    const timing = outcome + (wall == null ? "" : ` ${duration(wall)}`)
    const context = [node.id, kind]
    if (cached) context.push(title(node.state))
    if (retries) context.push(count(retries, "retry", "retries"))
    choice(tile, node.id === selected?.id, `${node.name} ${timing} · ${context.join(" · ")}`)
    tile.style.width = `${w}px`
    tile.append(" ", el("span", "entry", outcome, " ", el("code", "push", wall == null ? "" : duration(wall))))
    drawing.append(accent(tile, node))
  }
  $("canvas").replaceChildren(drawing)
  const tiles = [...drawing.children]
  const size = layout(nodes, available, Math.max(64, ...tiles.map(tile => tile.offsetHeight)))
  drawing.style.width = `${size.width}px`
  drawing.style.height = `${size.height}px`
  tiles.forEach((tile, index) => {
    const {x, y} = size.positions.get(nodes[index].id)
    Object.assign(tile.style, {left: `${x}px`, top: `${y}px`, height: `${size.h}px`})
  })
  drawing.prepend(wires(edges, size))
  const world = el("div", "world", drawing)
  const view = current()
  sizeGraph(world, view.zoom)
  return world
}

function sizeGraph(world, zoom) {
  const drawing = world.firstElementChild
  drawing.style.transform = `scale(${zoom})`
  world.style.width = `${parseFloat(drawing.style.width) * zoom}px`
  world.style.height = `${parseFloat(drawing.style.height) * zoom}px`
  $("fit").textContent = `${Math.round(zoom * 100)}%`
  $("fit").setAttribute("aria-label", `Fit graph. Current zoom ${Math.round(zoom * 100)} percent`)
}

function zoom(factor) {
  const canvas = $("canvas")
  const world = canvas.querySelector(".world")
  if (!world) return
  const drawing = world.firstElementChild
  const prev = current().zoom
  const next = factor ? Math.min(2, Math.max(.25, prev * factor)) :
    Math.max(mobile() ? .8 : .25, Math.min(1, canvas.clientWidth / drawing.offsetWidth, canvas.clientHeight / drawing.offsetHeight))
  const x = (canvas.scrollLeft + canvas.clientWidth / 2) / prev
  const y = (canvas.scrollTop + canvas.clientHeight / 2) / prev
  current().zoom = next
  sizeGraph(world, next)
  canvas.scrollTo(factor ? x * next - canvas.clientWidth / 2 : 0, factor ? y * next - canvas.clientHeight / 2 : 0)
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

function branchTools(node) {
  const tools = el("div", "branch")
  const anchors = el("div", "row", button("Focus here", () => focusGraph("both")))
  for (const anchor of ["from", "to"]) anchors.append(button(`Set ${title(anchor)}`, () => {
    $(anchor).value = node.id
    queryGraph()
  }))
  for (const direction of ["upstream", "downstream"]) {
    const text = direction === "upstream" ? "prerequisite" : "dependent"
    const group = el("div", "row", button(count(node[direction], text), () => focusGraph(direction), "link grow"))
    if (mode !== "graph") {
      tools.append(group)
      continue
    }
    for (const key of ["expanded", "collapsed"]) {
      const text = key === "expanded" ? "Expand" : "Collapse"
      const active = branches[key].some(pair => pair.taskId === node.id && pair.direction === direction)
      const control = button(text, () => toggleBranch(node.id, direction, key), "")
      control.disabled = !node[direction]
      group.append(choice(control, active, `${text} ${direction} of ${node.id}`))
    }
    tools.append(group)
  }
  if (mode === "graph") tools.append(anchors)
  return tools
}

export function canResumeDependencies(scope, page, id) {
  return scope.selected === id && !scope.from && !scope.to && Boolean(page?.nodes.some(node => node.id === id))
}

async function linkSelection() {
  minimized = mobile()
  if (mode !== "graph") {
    if (canResumeDependencies(scope, views.graph.page, selected.id)) await showMode("graph")
    else await focusGraph("both")
  } else {
    if (!views.waterfall.page?.nodes.some(node => node.id === selected.id)) {
      views.waterfall = {...fresh(), target: selected.id}
    }
    await showMode(timelineMode)
  }
  revealSelection()
}

function inspect(node) {
  const header = $("taskHeader")
  const box = $("facts")
  const details = $("details")
  const open = [...details.querySelectorAll("details[open]")].map(item => item.className)
  header.replaceChildren()
  box.replaceChildren()
  details.replaceChildren()
  const section = (label, cls, ...children) => {
    const action = el("span", "push", open.includes(cls) ? "Hide" : "Show")
    const item = el("details", cls, el("summary", "", label, action), ...children)
    item.open = open.includes(cls)
    item.ontoggle = () => { action.textContent = item.open ? "Hide" : "Show" }
    details.append(item)
  }
  const close = dismiss("Close inspector", closeInspector)
  if (!node) {
    header.style.removeProperty("--accent")
    header.append(el("h2", "", "Compare runs"), close)
    return
  }
  accent(header, node)
  const records = taskEvents(node)
  const span = activeSpan()
  header.append(el("h2", "", node.name), close)
  const actions = el("div", "row", el("code", "grow", node.id),
    button(mode === "graph" ? title(timelineMode) : "Dependencies", linkSelection))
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
  if (mode === "graph") details.append(branchTools(node))
  else section("Related tasks", "related", branchTools(node))
  section("Metadata", "metadata", metadata(node))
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
    box.append(stats)
    if (previous) box.append(el("p", "muted", `Retry: ${previous.data.reason ?? "failed attempt"}`))
    if (span.reason && !previous) box.append(el("p", failed(span.state) ? "bad" : "muted", span.reason))
    if (cache?.reason && cache.reason !== span.reason) box.append(el("p", "muted", `Cache ${span.cache}: ${cache.reason}`))
    const activity = el("div", "muted")
    if (previous && span.reason) activity.append(el("p", "", span.reason))
    if (assigned) activity.append(el("p", "", `Reserved ${assigned.cpu} CPU, ${assigned.memoryMiB} MiB`))
    if (cache?.weak) activity.append(el("p", "mono", `Weak: ${cache.weak}`))
    if (cache?.strong) activity.append(el("p", "mono", `Strong: ${cache.strong}`))
    for (const event of records.filter(item => item.attempt === span.attempt)) {
      const value = event.kind === "resource" ? `: CPU ${duration(event.data.cpuMs)}, Memory ${memory(event.data.memoryKiB)}` :
        event.kind === "sample" ? `: CPU ${duration(event.data.cpuMs)}, Peak ${memory(event.data.peakKiB)}` :
        event.data.reason ? `: ${event.data.reason}` : ""
      activity.append(el("p", "", `${duration(event.elapsedMs)} ${event.kind}${value}`))
    }
    if (activity.childElementCount) section("Activity", "activity", activity)
  }
}

function renderPage(view) {
  const {index, page, cursors} = view
  const bar = $("page")
  bar.replaceChildren()
  if (mode === "graph") {
    const focus = scope.from || scope.to ? `From ${scope.from ?? "any task"} to ${scope.to ?? "any task"}` : scope.selected ? `Focus: ${scope.selected}` : "All tasks"
    $("scope").textContent = `${focus}, ${count(page.edges.length, "edge")}`
    for (const [action, pairs] of Object.entries(branches)) for (const {taskId, direction} of pairs) {
      bar.append(button(`Reset ${taskId} ${direction} (${action})`, () => toggleBranch(taskId, direction, action), "tag"))
    }
  }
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
  const view = current()
  if (!view.page) return
  const {nodes, edges, empty: reason} = view.page
  const canvas = $("canvas")
  savePosition()
  const focused = document.activeElement.dataset.focus
  setInspector(selected ? !minimized || !mobile() : Boolean(comparing) && !mobile())
  $("direction").disabled = !selected || Boolean($("from").value || $("to").value)
  $("workerTip").hidden = true
  renderFilterOptions()
  renderPage(view)
  showFilters()
  $("tasks").replaceChildren(...nodes.map(node => new Option(node.name, node.id)))
  $("connections").replaceChildren()
  $("patterns").replaceChildren()
  if (reason === "no_path") {
    canvas.replaceChildren(empty("No path within depth", "Check the direction of From and To.", button("Increase depth", () => changeDepth(1))))
  } else if (reason === "no_matches" || (!nodes.length && !edges.length)) {
    const notice = empty("No matching tasks", filters.length ? button("Clear filters", () => applyFilters([])) : "Select another run or change the graph query.")
    if (mode !== "graph" && events.guest?.some(event => event.kind === "guestResource" && event.sequence <= view.page.sequence)) waterfall([], notice)
    else canvas.replaceChildren(notice)
  } else if (!nodes.length) {
    canvas.replaceChildren(empty("Connections across pages", ...edges.map(edge => el("code", "", `${edge.from} to ${edge.to}`))))
  } else if (mode === "graph") canvas.replaceChildren(graph(nodes, edges))
  else waterfall(nodes)
  inspect(selected)
  renderComparison()
  rendered = {mode, view, index: view.index, viewport: $("taskRows") ?? canvas}
  rendered.viewport.scrollTo(view.left, view.top)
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
    const page = await graphRequest({query: {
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
    page ??= await graphRequest(index ? {viewId: first.viewId, cursor: cursors[index], limit} : {query, limit}, signal)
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
  canvas.onscroll = () => { $("workerTip").hidden = true }
  let drag
  canvas.onpointerdown = event => {
    if (mode !== "graph" || event.target.closest("button") || event.button || event.pointerType === "touch") return
    drag = {x: event.clientX + canvas.scrollLeft, y: event.clientY + canvas.scrollTop}
    canvas.setPointerCapture(event.pointerId)
    canvas.classList.add("dragging")
  }
  canvas.onpointermove = event => {
    if (drag) canvas.scrollTo(drag.x - event.clientX, drag.y - event.clientY)
  }
  canvas.onlostpointercapture = () => {
    drag = null
    canvas.classList.remove("dragging")
  }
  canvas.onkeydown = event => {
    if (!event.key.startsWith("Arrow")) return
    const selector = mode === "workers" ? ".span" : ".node, button.fixed"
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
  $("runs").onclick = () => historyPicker()
  $("picker").onclose = () => pickerRequest?.abort()
  $("compare").onclick = () => historyPicker(true)
  $("refresh").onclick = refresh
  $("waterfall").onclick = () => showMode("waterfall")
  $("workers").onclick = () => showMode("workers")
  $("logs").onclick = () => showMode("logs")
  $("backTimeline").onclick = () => showMode(timelineMode)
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
  $("anchors").onsubmit = event => {
    event.preventDefault()
    queryGraph()
  }
  $("from").oninput = $("to").oninput = () => { $("direction").disabled = Boolean($("from").value || $("to").value) }
  $("more").onclick = () => changeDepth(1)
  $("less").onclick = () => changeDepth(-1)
  $("resetGraph").onclick = () => {
    resetScope()
    queryGraph()
  }
  $("smaller").onclick = () => zoom(1 / 1.2)
  $("larger").onclick = () => zoom(1.2)
  $("fit").onclick = () => zoom()
  document.addEventListener("click", event => {
    for (const menu of document.querySelectorAll(".menu[open]")) if (!menu.contains(event.target)) menu.open = false
  })
  document.addEventListener("keydown", event => {
    if (event.key === "Escape" && !$("picker").open) {
      const menu = document.querySelector(".menu[open]")
      if (menu) menu.open = false
      else if (event.target === $("terms")) $("terms").blur()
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
      if (selected && mode === "graph") revealSelection()
    }
  }).observe($("canvas"))
  bindCanvas()
  renderFilterOptions()
  switchRun()
}

if (typeof document !== "undefined") start()
