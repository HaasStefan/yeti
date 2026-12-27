const endpoint = "/api/worktrees"
const unknown = "Unknown"
const validName = value => typeof value === "string" && /^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$/.test(value)
const known = value => Number.isSafeInteger(value) && value >= 0
const dateFormat = new Intl.DateTimeFormat("en-GB", {dateStyle: "medium", timeStyle: "short"})
const numberFormat = new Intl.NumberFormat("en-US", {maximumFractionDigits: 2})

function bytes(value) {
  if (!known(value)) return unknown
  const units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"]
  let i = 0
  while (value >= 1024 && i < units.length - 1) {
    value /= 1024
    i++
  }
  return `${numberFormat.format(value)} ${units[i]}`
}

function age(ms) {
  if (!known(ms)) return unknown
  for (const [unit, size] of [["d", 86400000], ["h", 3600000], ["min", 60000], ["s", 1000]]) {
    if (ms >= size) return `${Math.floor(ms / size)} ${unit}`
  }
  return "<1 s"
}

export function inventory(data) {
  const invalid = "Could not verify the worktree list. Refresh from the active Yeti worktree."
  if (!data || !validName(data.repo) || !validName(data.active) || !Array.isArray(data.worktrees)) throw Error(invalid)
  const names = new Set(), ids = new Set()
  const rows = data.worktrees.map(row => {
    if (!row || !validName(row.name) || names.has(row.name) || row.repo !== data.repo) throw Error(invalid)
    if (row.id != null && (!validName(row.id) || ids.has(row.id))) throw Error(invalid)
    names.add(row.name)
    ids.add(row.id)
    return {...row, current: row.name === data.active}
  })
  const active = rows.find(row => row.current)
  if (!active || active.state !== "ready" || !active.id) throw Error(invalid)
  rows.sort((a, b) => Number(b.current) - Number(a.current) || (a.name < b.name ? -1 : 1))
  const sizes = rows.map(row => row.privateBytes).filter(known)
  const total = sizes.reduce((sum, value) => sum + value, 0)
  return {
    repo: data.repo, active, rows, sharedBytes: data.sharedBytes,
    totalBytes: data.totalBytes, availableBytes: data.availableBytes,
    privateBytes: sizes.length === rows.length && known(total) ? total : null,
    largest: Math.max(0, ...sizes), missing: rows.length - sizes.length
  }
}

export function diskUsage({totalBytes, availableBytes, sharedBytes, privateBytes, rows}) {
  if (![totalBytes, availableBytes, sharedBytes, privateBytes].every(known)) {
    return {error: "Disk breakdown unavailable. Some measurements are unknown. Refresh to measure again."}
  }
  const remainder = totalBytes - availableBytes - sharedBytes - privateBytes
  if (!totalBytes || remainder < 0) {
    return {error: "Disk breakdown unavailable. Capacity and allocations do not agree. Refresh to measure again."}
  }
  const ranked = [...rows].sort((a, b) => b.privateBytes - a.privateBytes || a.name.localeCompare(b.name, "en"))
  const privateParts = ranked.slice(0, 4).map((row, i) =>
    ({space: `private-${i}`, name: row.name, value: row.privateBytes}))
  const smaller = ranked.slice(4)
  if (smaller.length) {
    const name = smaller.length === 1 ? "1 smaller worktree" : `${smaller.length} smaller worktrees`
    privateParts.push({space: "remaining", name, value: smaller.reduce((sum, row) => sum + row.privateBytes, 0)})
  }
  const parts = [
    {space: "available", name: "Available", value: availableBytes},
    {space: "shared", name: "Shared bases", value: sharedBytes},
    ...privateParts,
    {space: "other", name: "Other / reserved", value: remainder}
  ]
  return {parts, totalBytes}
}

function diskArc(start, end) {
  const point = fraction => {
    const angle = fraction * Math.PI * 2
    return `${60 + 48 * Math.sin(angle)} ${60 - 48 * Math.cos(angle)}`
  }
  return `M${point(start)} A48 48 0 0 1 ${point((start + end) / 2)} A48 48 0 0 1 ${point(end)}`
}

export function createRequest(repo, name, revision) {
  if (!validName(repo) || !validName(name)) throw Error("Start with a letter or digit. Use up to 64 letters, digits, hyphens or underscores.")
  if (!revision || revision === "@" || revision.startsWith("-") || revision.endsWith(".") ||
    revision.includes("..") || revision.includes("@{") || /[\x00-\x20\x7f~^:?*\\[]/.test(revision) ||
    /^refs\/(?!heads\/|tags\/)/.test(revision) || revision.split("/").some(part => !part || part.startsWith(".") || part.endsWith(".lock"))) {
    throw Error("Enter a branch, tag or full commit ID, not a path or revision expression.")
  }
  return {repo, name, revision}
}

function removable(row) {
  return row && !row.current && row.state === "ready" && validName(row.id)
}

export function removalRequest(snapshot, target, latest, retain) {
  const row = latest.rows.find(item => item.name === target.name)
  if (typeof retain !== "boolean" || !removable(target) || !removable(row) || row.id !== target.id ||
    row.repo !== target.repo || latest.repo !== snapshot.repo || latest.active.id !== snapshot.active.id ||
    latest.active.name !== snapshot.active.name || row.commit !== target.commit) {
    throw Error("The worktree changed. Review the refreshed list before confirming removal again.")
  }
  return {repo: latest.repo, name: row.name, id: row.id, retain, confirm: true}
}

function actionError(error, name) {
  switch (error.code) {
    case "needs_retention": return `${name} has changes. Select “Keep a copy” to preserve them before removal.`
    case "busy": return `${name} is in use. Close open files and release mounts before trying again.`
    case "conflict": return error.message || "The worktree changed. Review the refreshed list."
    case "forbidden": return "The daemon refused this change. Check ownership and the active repository."
    case "failed": return `Could not confirm the change. Run yeti inspect ${name} in the guest before trying again.`
    case "invalid_request": return error.message || "Check the worktree name and revision."
    default: return `Could not confirm the change to ${name}. Check the current list before trying again. ${error.message}`
  }
}

export function mount(root, {api, signal, el, button}) {
  const refresh = button("Refresh", () => load(), "framed")
  const create = button("New worktree", () => open(), "primary")
  const context = el("div", "muted")
  const title = el("div", "", el("h1", "", "Worktrees"), context)
  const head = el("div", "pageHead", title, el("div", "actions", refresh, create))
  const message = el("div", "message")
  const content = el("div", "worktreeContent")
  const dialog = el("dialog", "worktreeDialog")
  create.id = "newWorktree"
  refresh.id = "refreshWorktrees"
  message.id = "worktreeMessage"
  message.setAttribute("role", "status")
  dialog.id = "worktreeDialog"
  dialog.setAttribute("aria-labelledby", "worktreeDialogTitle")
  root.replaceChildren(head, message, content, dialog)
  let snapshot, busy = false

  const size = value => {
    const label = el("code", "", bytes(value))
    if (known(value)) label.title = `${numberFormat.format(value)} bytes`
    return label
  }
  const setBusy = value => {
    busy = value
    refresh.disabled = busy
    create.disabled = busy || !snapshot
    content.inert = busy
    content.setAttribute("aria-busy", busy)
  }
  const say = (text, bad = false) => {
    message.classList.toggle("bad", bad)
    message.textContent = text
    message.hidden = !text
  }

  function diskPanel() {
    const {totalBytes, availableBytes, sharedBytes, privateBytes} = snapshot
    const {parts, error} = diskUsage(snapshot)
    const panel = el("section", "dataPanel diskUsage")
    panel.setAttribute("aria-label", "Guest data disk")
    if (error) {
      const metric = (label, value) => el("div", "", el("span", "", label), el("strong", "", size(value)))
      panel.append(el("div", "metrics", metric("Guest disk capacity", totalBytes), metric("Available", availableBytes),
        metric("Private worktrees", privateBytes), metric("Shared bases", sharedBytes)), el("p", "muted", error))
      return panel
    }
    const ring = document.createElementNS("http://www.w3.org/2000/svg", "svg")
    ring.setAttribute("viewBox", "0 0 120 120")
    ring.setAttribute("role", "img")
    ring.setAttribute("aria-label", `Guest data disk: ${bytes(availableBytes)} available of ${bytes(totalBytes)}`)
    const amount = el("strong")
    const center = el("small")
    const donut = el("div", "diskDonut", ring, el("div", "", amount, center))
    const group = (name, total) => el("div", "diskLegend", el("h2", "", name, size(total)))
    const disk = group("Guest data disk", totalBytes)
    const trees = group("Private worktrees", privateBytes)
    const note = el("small", "muted diskNote")
    panel.append(donut, disk, trees)
    let pinned, offset = 0
    const show = item => {
      const selected = item ?? pinned
      amount.textContent = bytes(selected ? selected.value : availableBytes)
      center.textContent = selected ? selected.percent : "Available"
      note.textContent = selected ? `${selected.name}: ${numberFormat.format(selected.value)} bytes` : "Each shared base counted once"
      for (const entry of parts) {
        entry.control.setAttribute("aria-pressed", entry === pinned)
        entry.control.classList.toggle("highlight", entry === selected)
        entry.path?.classList.toggle("highlight", entry === selected)
      }
    }
    for (const item of parts) {
      const {space, name, value} = item
      const percent = 100 * value / totalBytes
      item.percent = percent > 0 && percent < .01 ? "<0.01%" :
        percent > 99.99 && percent < 100 ? ">99.99%" : `${numberFormat.format(percent)}%`
      const pin = () => {
        pinned = pinned === item ? null : item
        show()
      }
      const control = button(el("span", "", name), pin, "diskKey")
      control.dataset.space = space
      control.append(" ", size(value))
      control.setAttribute("aria-label", `${name} ${bytes(value)}, ${item.percent} of guest disk, ${numberFormat.format(value)} bytes`)
      control.onfocus = control.onpointerenter = () => show(item)
      control.onblur = control.onpointerleave = () => show()
      const group = ["available", "shared", "other"].includes(space) ? disk : trees
      group.append(control)
      item.control = control
      if (value > 0) {
        const path = document.createElementNS(ring.namespaceURI, "path")
        path.setAttribute("class", "diskSlice")
        path.dataset.space = space
        path.dataset.bytes = value
        path.setAttribute("d", diskArc(offset / totalBytes, (offset + value) / totalBytes))
        path.onpointerenter = () => show(item)
        path.onpointerleave = () => show()
        path.onclick = pin
        ring.append(path)
        item.path = path
      }
      offset += value
    }
    disk.append(note)
    show()
    return panel
  }

  function worktreeRow(row) {
    const name = el("th", "", el("code", "", row.name))
    name.scope = "row"
    if (row.current) name.append(el("span", "currentTree", "Current"))
    const state = row.state ? row.state[0].toUpperCase() + row.state.slice(1) : unknown
    const status = el("td", "treeState", state)
    if (row.state === "recovery") {
      status.classList.add("bad")
      status.append(el("small", "", "Run ", el("code", "", `yeti inspect ${row.name}`)))
    }
    const commit = el("code", "", row.commit?.slice(0, 10) || unknown)
    if (row.commit) commit.title = row.commit
    const created = known(row.createdMs) && row.createdMs <= 8640000000000000 ? new Date(row.createdMs) : null
    const date = el("small", "", created ? dateFormat.format(created) : unknown)
    if (created) date.title = created.toISOString()
    const when = el("td", "treeTime", el("code", "", age(row.ageMs)), date)
    const bar = el("span", "treeBar")
    bar.setAttribute("aria-hidden", "true")
    if (known(row.privateBytes)) {
      const fill = el("span")
      fill.style.width = `${100 * row.privateBytes / (snapshot.largest || 1)}%`
      if (row.privateBytes) fill.style.minWidth = "1px"
      bar.title = `Largest private allocation: ${bytes(snapshot.largest)}`
      bar.append(fill)
    }
    const storage = el("td", "treeSize numeric", el("div", "row", bar, size(row.privateBytes)))
    const action = el("td", "treeAction")
    if (removable(row)) {
      const remove = button("Remove", () => open(row), "removeWorktree")
      remove.setAttribute("aria-label", `Remove ${row.name}`)
      action.append(remove)
    } else if (!row.id) action.append(el("small", "", "Unverified"))
    return el("tr", row.current ? "activeTree" : "", name, status, el("td", "treeCommit", commit), when, storage, action)
  }

  function render() {
    const {rows, repo} = snapshot
    context.replaceChildren("Repository ", el("code", "", repo))
    const table = el("table", "dataTable worktreeTable")
    table.setAttribute("aria-label", `Worktrees in ${repo}`)
    const headers = ["Name", "State", "Base commit", "Age / Created", "Private storage", "Actions"]
    const body = el("tbody")
    table.append(el("thead", "", el("tr", "", ...headers.map((text, i) => {
      const header = el("th", i >= 4 ? "numeric" : "", text)
      header.scope = "col"
      return header
    }))), body)
    const search = el("input")
    search.type = "search"
    search.placeholder = "Filter by name or commit"
    search.setAttribute("aria-label", "Filter by name or commit")
    search.value = content.querySelector("input")?.value ?? ""
    const renderRows = () => {
      const query = search.value.trim().toLowerCase()
      const matches = rows.filter(row => row.name.toLowerCase().includes(query) || row.commit?.toLowerCase().includes(query))
      body.replaceChildren(...matches.map(worktreeRow))
      if (!matches.length) {
        const cell = el("td", "muted", "No matching worktrees.")
        cell.colSpan = headers.length
        body.append(el("tr", "", cell))
      }
    }
    search.oninput = renderRows
    renderRows()
    const heading = el("div", "dataHeader", el("h2", "", `Allocation by worktree (${rows.length})`), search)
    content.replaceChildren(diskPanel(), el("section", "dataPanel", heading, el("div", "tableScroll", table)))
  }

  async function read() {
    const result = await api(endpoint, null, signal)
    signal.throwIfAborted()
    return inventory(result)
  }

  async function load(text = "", failed = false) {
    if (busy || signal.aborted) return
    setBusy(true)
    say(text || "Reading worktrees…", failed)
    try {
      snapshot = await read()
      render()
      say(text, failed)
    } catch (error) {
      if (signal.aborted) return
      snapshot = null
      context.textContent = ""
      const action = error.code === "unavailable" ?
        "Open the dashboard in a ready Yeti worktree. Check the guest daemon, then refresh." : error.message
      content.replaceChildren(el("div", "empty", el("h2", "", "Worktrees unavailable"), el("p", "", action),
        el("code", "", "systemctl is-active yetid.service")))
      say(text, failed)
    } finally {
      if (!signal.aborted) setBusy(false)
    }
  }

  function open(target) {
    if (busy || !snapshot || dialog.open || signal.aborted || (target && !removable(target))) return
    const heading = el("h2", "", target ? `Remove ${target.name}?` : "New worktree")
    heading.id = "worktreeDialogTitle"
    const scope = el("p", "muted", "Repository ", el("code", "", snapshot.repo))
    const form = el("form", "", heading, scope)
    const name = el("input"), revision = el("input"), retain = el("input")
    if (target) {
      scope.append(el("span", "treeBase", "Base commit ", el("code", "", target.commit)))
      retain.id = "retainWorktree"
      retain.type = "checkbox"
      retain.checked = true
      const help = el("p", "muted")
      retain.onchange = () => {
        help.textContent = retain.checked ? "Save the files and private Git state as an independent copy before removal." :
          "No copy will be saved. The daemon refuses removal if it finds changes."
      }
      retain.onchange()
      form.append(el("label", "row", retain, "Keep a copy"), help)
    } else {
      name.id = "worktreeName"
      name.maxLength = 64
      name.placeholder = "Worktree name"
      revision.id = "worktreeRevision"
      revision.placeholder = "Branch, tag or commit ID"
      for (const [input, label] of [[name, "Name"], [revision, "Revision"]]) {
        input.required = true
        input.autocomplete = "off"
        input.spellcheck = false
        form.append(el("label", "treeField", label, input))
      }
    }
    const error = el("p", "bad")
    error.setAttribute("role", "alert")
    const cancel = button("Cancel", () => dialog.close(), "framed")
    const submit = el("button", target ? "danger" : "primary", target ? "Remove worktree" : "Create worktree")
    submit.type = "submit"
    submit.id = "submitWorktree"
    cancel.id = "cancelWorktree"
    form.append(error, el("div", "actions", cancel, submit))
    form.onsubmit = async event => {
      event.preventDefault()
      if (busy || !dialog.open || !snapshot || signal.aborted) return
      let body
      if (!target) {
        try {
          body = createRequest(snapshot.repo, name.value, revision.value)
          if (snapshot.rows.some(row => row.name === name.value)) throw Error("This name is already in use. Choose another name.")
        } catch (problem) {
          error.textContent = problem.message
          return
        }
      }
      const keep = retain.checked
      setBusy(true)
      for (const control of form.elements) control.disabled = true
      submit.textContent = target ? "Removing…" : "Creating…"
      let text, failed = false, sent = false
      try {
        if (target) body = removalRequest(snapshot, target, await read(), keep)
        signal.throwIfAborted()
        const path = target ? "remove" : "create"
        sent = true
        const result = await api(`${endpoint}/${path}`, body, signal)
        if (result?.name !== body.name || (target ? result.retained !== keep : result.repo !== body.repo)) {
          throw Error("Unexpected daemon reply.")
        }
        text = target ? `Removed ${body.name}. ${result.retained ? "An independent copy was saved in the guest." : "No copy was saved."}` : `Created ${body.name}.`
      } catch (problem) {
        failed = true
        text = sent ? actionError(problem, target?.name ?? name.value) : `No change was sent. ${problem.message}`
      }
      if (signal.aborted) return
      dialog.close()
      setBusy(false)
      await load(text, failed)
      if (!signal.aborted) refresh.focus({preventScroll: true})
    }
    dialog.replaceChildren(form)
    dialog.showModal()
    if (target) cancel.focus()
    else name.focus()
  }
  dialog.oncancel = event => { if (busy) event.preventDefault() }
  signal.addEventListener("abort", () => dialog.close(), {once: true})
  return load()
}
