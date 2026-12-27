const pageSize = 50
const maxSelected = 100
const lifetime = 5 * 60 * 1000
const validId = value => typeof value === "string" && /^[0-9a-f]{64}$/.test(value)
const number = n => n.toLocaleString("en-US")
const time = ms => new Date(ms).toLocaleString("en-GB", {dateStyle: "medium", timeStyle: "medium"})
const rate = value => value == null ? "N/A" : `${+(value * 100).toFixed(1)}%`
const count = (n, one, many = `${one}s`) => `${number(n)} ${n === 1 ? one : many}`

function bytes(size) {
  if (size < 1024) return `${size} B`
  const power = Math.min(4, Math.floor(Math.log2(size) / 10))
  return `${+(size / 1024 ** power).toFixed(2)} ${["B", "KiB", "MiB", "GiB", "TiB"][power]}`
}

function uptime(ms) {
  const seconds = Math.floor(ms / 1000)
  if (seconds < 60) return `${seconds} s`
  const minutes = Math.floor(seconds / 60)
  if (minutes < 60) return `${minutes}m ${seconds % 60}s`
  const hours = Math.floor(minutes / 60)
  return hours < 24 ? `${hours}h ${minutes % 60}m` : `${Math.floor(hours / 24)}d ${hours % 24}h`
}

export function reuseRate({hit, miss}) {
  return hit + miss ? hit / (hit + miss) : null
}

export function cacheScope(project, choice) {
  if (!project) throw Error("Refresh to verify the current project.")
  if (choice === "all") return Object.freeze({project, all: true})
  if (!Array.isArray(choice) || !choice.length || choice.length > maxSelected ||
      new Set(choice).size !== choice.length || !choice.every(validId)) {
    throw Error(`Select 1 to ${maxSelected} distinct cache entries.`)
  }
  return Object.freeze({project, ids: Object.freeze([...choice])})
}

export function confirmation(scope, token, start) {
  if (!validId(token)) throw Error("Invalid preview. Refresh before continuing.")
  let used = false
  return (now = Date.now()) => {
    if (used || now < start || now - start >= lifetime) throw Error("Preview expired. Request a new preview.")
    used = true
    return {...scope, token, confirm: true}
  }
}

export function mount(root, {api, signal, el, button}) {
  const selected = new Map()
  const refresh = button("Refresh", () => load(0, true), "framed")
  refresh.id = "cacheRefresh"
  const updated = el("span", "muted")
  const project = el("p")
  const heading = el("div", "pageHead", el("div", "", el("h1", "", "Cache"), project),
    el("div", "actions", updated, refresh))
  const result = el("div", "message")
  result.id = "cacheResult"
  result.setAttribute("role", "status")
  const error = el("div", "notice bad")
  error.setAttribute("role", "alert")
  const content = el("div", "cacheContent")
  const dialog = el("dialog")
  dialog.id = "evictDialog"
  dialog.setAttribute("aria-labelledby", "evictTitle")
  root.replaceChildren(heading, result, error, content, dialog)
  let data, loading = false, blocked = false, applying = false, expiry

  const size = value => {
    const text = el("span", "mono", bytes(value))
    text.title = `${number(value)} bytes`
    return text
  }
  const metric = (name, value, caption) => el("div", "", el("span", "", name), el("strong", "", value), el("small", "", caption))

  function statistics({server, inventory, history}) {
    const {artifactCount, artifactBytes, entryCount, logicalBytes} = inventory
    return el("div", "metrics",
      metric("Stored locally", size(artifactBytes), count(artifactCount, "unique artifact")),
      metric("Cache entries", number(entryCount), `${bytes(logicalBytes)} logical output size`),
      metric("Reuse rate", rate(history.reuseRate), "Hits / (hits + misses)"),
      metric("Server uptime", uptime(server.uptimeMs), "Local Rust service"))
  }

  function historyPanel(history) {
    const {hit, miss, bypass, runCount, trend} = history
    const panel = el("section", "dataPanel cacheHistory",
      el("div", "dataHeader", el("h2", "", "Cache decisions"), el("span", "muted", `All ${count(runCount, "retained run")}`)))
    if (!runCount) {
      panel.append(el("div", "empty", "No recorded runs. Cache decisions will appear after a build."))
      return panel
    }
    const decisions = el("dl", "decisionCounts")
    for (const [name, value] of [["Hits", hit], ["Misses", miss], ["Bypasses", bypass]]) {
      decisions.append(el("dt", "", name), el("dd", "", number(value)))
    }
    const readout = el("div", "muted trendReading")
    const bars = el("div", "trendBars")
    const scale = el("div", "trendScale", el("span", "", "100%"), el("span", "", "50%"), el("span", "", "0%"))
    const chart = el("div", "cacheTrend", el("div", "row", el("strong", "", "Reuse by run"),
      el("span", "muted push", `Last ${count(trend.length, "run")}, oldest first`)), el("div", "trendPlot", scale, bars), readout)
    const describe = run => `#${run.runId} · ${time(run.startedMs)} · ${rate(reuseRate(run))} · ${count(run.hit, "hit")}, ${count(run.miss, "miss", "misses")}, ${count(run.bypass, "bypass", "bypasses")}`
    for (const run of trend) {
      const value = reuseRate(run)
      const bar = el("span", "trendBar")
      if (value != null) bar.style.height = `${100 * value}%`
      const label = describe(run)
      const inspect = () => { readout.textContent = label }
      const column = button(bar, inspect, "trendColumn")
      column.append(el("span", "trendId", `#${run.runId}`))
      column.title = label
      column.setAttribute("aria-label", label)
      column.onfocus = column.onpointerenter = inspect
      if (value == null) column.classList.add("noRate")
      bars.append(column)
    }
    readout.textContent = trend.length ? describe(trend.at(-1)) : "No recent runs."
    panel.append(el("div", "decisionBody", decisions, chart))
    return panel
  }

  function inventoryPanel(inventory, offset) {
    const {entries, entryCount, nextOffset, missingCount, corruptCount, orphanCount, orphanBytes} = inventory
    const some = button("Preview selection", () => preview([...selected.keys()]), "primary")
    const all = button("Preview whole cache", () => preview("all"), "framed")
    some.id = "cacheSelected"
    all.id = "cacheAll"
    const reset = button("Clear selection", () => {
      selected.clear()
      sync()
    }, "link")
    const controls = el("div", "actions", reset, all, some)
    const panel = el("section", "dataPanel cacheInventory", el("div", "dataHeader", el("h2", "", "Inventory"), controls))
    const summary = el("div", "cacheNotes muted")
    if (data.history.activeRunCount) summary.append(el("p", "bad", "A build is active. Refresh after it finishes to preview eviction."))
    if (missingCount || corruptCount) summary.append(el("p", "bad", `Integrity issues: ${number(missingCount)} missing, ${number(corruptCount)} corrupt.`))
    if (orphanCount) summary.append(el("p", "", `${count(orphanCount, "unreferenced artifact")} (${bytes(orphanBytes)}). Only whole-cache eviction can remove these.`))
    const checks = []
    const selectPage = el("input")
    selectPage.type = "checkbox"
    selectPage.setAttribute("aria-label", "Select this page")
    selectPage.onchange = () => {
      for (const {id, taskId} of entries) {
        if (selectPage.checked) selected.set(id, taskId)
        else selected.delete(id)
      }
      sync()
    }
    function sync() {
      const disabled = blocked || Boolean(data.history.activeRunCount)
      const chosen = entries.filter(entry => selected.has(entry.id)).length
      selectPage.checked = chosen === entries.length && chosen > 0
      selectPage.indeterminate = chosen > 0 && chosen !== entries.length
      selectPage.disabled = disabled || (selected.size + entries.length - chosen > maxSelected && !selectPage.checked)
      for (const [box, id] of checks) {
        box.checked = selected.has(id)
        box.disabled = disabled || (!box.checked && selected.size >= maxSelected)
      }
      reset.hidden = !selected.size
      some.textContent = selected.size ? `Preview ${selected.size} selected` : "Preview selection"
      some.disabled = disabled || !selected.size
      all.disabled = disabled || !(entryCount || orphanCount)
    }
    if (!entries.length) panel.append(el("div", "empty", entryCount ? "No entries on this page. Refresh the inventory." : "No cached entries."))
    else {
      summary.append(el("p", "", `Select up to ${maxSelected} entries. Logical sizes include shared outputs. Preview eviction to see what can be freed.`))
      const table = el("table", "dataTable cacheTable")
      table.setAttribute("aria-label", "Local cache entries")
      const tbody = el("tbody")
      table.append(el("thead", "", el("tr", "", el("th", "", el("label", "row", selectPage, el("span", "", "Select this page"))), el("th", "", "Task / entry ID"),
        el("th", "numeric", "Artifacts"), el("th", "numeric", "Logical size"), el("th", "", "Integrity"))), tbody)
      for (const entry of entries) {
        const {id, taskId, logicalBytes, artifactCount, missingCount, corruptCount} = entry
        const name = taskId ?? "Unknown task"
        const check = el("input")
        check.type = "checkbox"
        check.setAttribute("aria-label", `Select ${name} ${id}`)
        check.onchange = () => {
          if (check.checked) selected.set(id, taskId)
          else selected.delete(id)
          sync()
        }
        checks.push([check, id])
        const integrity = []
        if (missingCount) integrity.push(`${number(missingCount)} missing`)
        if (corruptCount) integrity.push(`${number(corruptCount)} corrupt`)
        const identifier = el("code", "muted", id)
        identifier.title = id
        tbody.append(el("tr", "", el("td", "", check), el("td", "cacheIdentity", el("strong", "", name), identifier),
          el("td", "numeric", number(artifactCount), el("span", "mobileUnit", artifactCount === 1 ? " artifact" : " artifacts")), el("td", "numeric", size(logicalBytes)),
          el("td", integrity.length ? "bad" : "muted", integrity.join(", ") || "OK")))
      }
      panel.append(el("div", "tableScroll", table))
    }
    if (summary.childElementCount) controls.parentElement.after(summary)
    if (offset || nextOffset != null) {
      const prev = button("Previous", () => load(Math.max(0, offset - pageSize), false, true), "framed")
      const next = button("Next", () => load(nextOffset, false, true), "framed")
      prev.disabled = !offset
      next.disabled = nextOffset == null
      panel.append(el("div", "actions cachePaging", `Page ${offset / pageSize + 1} of ${Math.ceil(entryCount / pageSize)}`, prev, next))
    }
    sync()
    return panel
  }

  async function load(offset, reset = false, pageChange = false) {
    if (loading || applying || signal.aborted) return
    loading = refresh.disabled = content.inert = true
    content.setAttribute("aria-busy", "true")
    error.replaceChildren()
    if (!data) content.replaceChildren(el("div", "empty", "Loading cache…"))
    try {
      const fresh = await api(`/api/cache?offset=${offset}&limit=${pageSize}`, null, signal)
      signal.throwIfAborted()
      if (reset || fresh.project !== data?.project) selected.clear()
      if (reset) {
        blocked = false
        result.replaceChildren()
      }
      data = fresh
      project.replaceChildren("Local storage for ", el("code", "", data.project))
      updated.textContent = `Updated ${new Date().toLocaleTimeString()}`
      content.replaceChildren(statistics(data), historyPanel(data.history), inventoryPanel(data.inventory, offset))
      if (pageChange) content.querySelector(".cacheInventory").scrollIntoView({block: "start"})
    } catch (cause) {
      if (signal.aborted) return
      data = null
      selected.clear()
      content.replaceChildren()
      error.textContent = `Could not load cache. ${cause.message} Refresh to try again.`
    } finally {
      loading = refresh.disabled = content.inert = false
      content.removeAttribute("aria-busy")
    }
  }

  function failures(items) {
    return el("ul", "bad", ...items.map(item => el("li", "", item)))
  }

  function report(text, problems = []) {
    result.replaceChildren(text)
    result.classList.toggle("bad", Boolean(problems.length))
    if (problems.length) result.append(failures(problems))
    result.scrollIntoView({block: "nearest"})
  }

  async function recover(cause, write) {
    selected.clear()
    if (cause.code === "busy") blocked = true
    const action = blocked ? "Wait for active work to finish, then refresh." : "Check inventory and request a new preview."
    const refused = ["busy", "forbidden", "invalid_request", "stale_preview"].includes(cause.code)
    const status = write && !refused ? "Eviction outcome unknown." : "Eviction not performed."
    report(`${status} ${action}`, [cause.message])
    await load(0)
  }

  async function preview(choice) {
    if (!data || blocked || loading || applying || dialog.open || data.history.activeRunCount) return
    const whole = choice === "all"
    const scope = cacheScope(data.project, choice)
    const previewRequest = new AbortController()
    const close = () => {
      previewRequest.abort()
      clearTimeout(expiry)
      dialog.close()
    }
    const cancel = button("Cancel", close, "framed")
    cancel.id = "evictCancel"
    const title = el("h2", "", whole ? "Evict the whole project cache?" : "Evict selected entries?")
    title.id = "evictTitle"
    const actions = el("div", "actions", cancel)
    const body = el("div", "evictSummary", "Checking the selected cache entries…")
    dialog.replaceChildren(title, body, actions)
    dialog.oncancel = event => {
      event.preventDefault()
      if (!applying) close()
    }
    dialog.showModal()
    cancel.focus()
    const start = Date.now()
    try {
      const plan = await api("/api/cache/preview", scope, AbortSignal.any([signal, previewRequest.signal]))
      if (signal.aborted || !dialog.open || previewRequest.signal.aborted) return
      const confirm = confirmation(scope, plan.token, start)
      const amount = n => `${bytes(n)} (${number(n)} bytes)`
      body.replaceChildren(el("p", "", whole ? `All cached results and unreferenced artifacts in ${scope.project}.` :
        `${count(scope.ids.length, "selected entry", "selected entries")} in ${scope.project}.`))
      if (!whole) {
        const list = el("ul", "evictList")
        list.tabIndex = 0
        list.setAttribute("aria-label", "Selected cache entries")
        for (const id of scope.ids) list.append(el("li", "", selected.get(id) ?? "Unknown task", el("code", "muted", id)))
        body.append(list)
      }
      const facts = el("dl")
      for (const [key, value] of [["Entries to remove", plan.entries], ["Artifacts", plan.artifactCount],
        ["Reclaimable", amount(plan.reclaimableBytes)], ["Shared bytes kept", amount(plan.sharedBytes)], ["Skipped", plan.skipped]]) {
        facts.append(el("dt", "", key), el("dd", "", value))
      }
      body.append(facts, el("p", "muted", "Source files, worktrees, run history and logs remain. A later build may need to run these tasks again."))
      if (plan.failures.length) body.append(failures(plan.failures))
      if (!plan.entries && !plan.artifactCount) {
        cancel.textContent = "Close"
        body.append(el("p", "", "Nothing can be evicted."))
        return
      }
      function expire() {
        submit.disabled = true
        body.append(el("p", "bad", "Preview expired. Cancel and request a new preview."))
      }
      const submit = button(whole ? "Evict whole cache" : "Evict selected", async () => {
        if (applying || submit.disabled) return
        clearTimeout(expiry)
        if (Date.now() < start || Date.now() - start >= lifetime) return expire()
        applying = submit.disabled = cancel.disabled = true
        submit.textContent = "Evicting…"
        try {
          const applied = await api("/api/cache/evict", confirm(), signal)
          if (signal.aborted) return
          dialog.close()
          applying = false
          selected.clear()
          report(`Removed ${count(applied.entries, "entry", "entries")}. Reclaimed ${amount(applied.reclaimedBytes)}. Skipped ${applied.skipped}. ${count(applied.failures.length, "failure")}.`, applied.failures)
          await load(0)
        } catch (cause) {
          if (signal.aborted) return
          dialog.close()
          applying = false
          await recover(cause, true)
        }
      }, "danger")
      submit.id = "evictConfirm"
      actions.append(submit)
      expiry = setTimeout(expire, Math.max(0, start + lifetime - Date.now()))
    } catch (cause) {
      if (signal.aborted || previewRequest.signal.aborted || !dialog.open) return
      dialog.close()
      await recover(cause, false)
    }
  }
  signal.addEventListener("abort", () => {
    if (dialog.open) dialog.close()
    clearTimeout(expiry)
  }, {once: true})
  return load(0)
}
