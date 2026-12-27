import test from "node:test"
import assert from "node:assert/strict"
import {createRequest, inventory, removalRequest} from "../worktrees.js"

const active = {id: "guest-001", name: "main", repo: "demo", state: "ready", commit: "a".repeat(40), privateBytes: 512}
const other = {...active, id: "guest-002", name: "branch", privateBytes: 1024}
const data = {project: "ui", repo: "demo", active: "main", sharedBytes: 8192, worktrees: [other, active]}

test("wt_03_inventory keeps shared storage separate and legacy measurements unknown", () => {
  const report = inventory(data)
  assert.equal(report.rows[0].name, data.active)
  assert.equal(report.sharedBytes, 8192)
  assert.equal(report.privateBytes, 1536)
  const legacy = inventory({...data, sharedBytes: null, worktrees: [active, {...other, privateBytes: null, createdMs: null}]})
  assert.equal(legacy.privateBytes, null)
  assert.equal(legacy.sharedBytes, null)
  assert.equal(legacy.missing, 1)
  assert.equal(legacy.largest, 512)
  assert.equal(inventory({...data, worktrees: [{...active, privateBytes: 0}]}).privateBytes, 0)
})

test("wt_03_inventory requires one verified active worktree in a single repository", () => {
  for (const worktrees of [[], [other], [{...active, state: "recovery"}], [{...active, id: null}],
    [active, {...other, repo: "foreign"}], [active, {...other, id: active.id}], [active, {...other, name: active.name}]]) {
    assert.throws(() => inventory({...data, worktrees}), /verify/)
  }
})

test("wt_03_create sends only the registered repository, valid name and revision", () => {
  assert.deepEqual(createRequest("demo", "change_2", "refs/heads/fix/throttle"),
    {repo: "demo", name: "change_2", revision: "refs/heads/fix/throttle"})
  for (const name of ["", "/repo", "../path", "x".repeat(65), "-foo", "a b"]) {
    assert.throws(() => createRequest("demo", name, "main"))
  }
  for (const revision of ["", "--help", "/repo", "dir/../src", "a~1", "refs/remotes/origin/main", "file:branch", "a.lock", "bad ref"]) {
    assert.throws(() => createRequest("demo", "new", revision))
  }
})

test("wt_03_removal binds confirmation to both identities, the original name and ready state", () => {
  const original = inventory(data)
  const target = original.rows[1]
  for (const retain of [false, true]) {
    assert.deepEqual(removalRequest(original, target, inventory(data), retain),
      {repo: "demo", name: "branch", id: other.id, retain, confirm: true})
  }
  assert.throws(() => removalRequest(original, original.active, original, true))
  assert.throws(() => removalRequest(original, target, original, undefined))
  for (const worktrees of [[active], [{...active, id: "replacement"}, other], [active, {...other, id: "replacement"}],
    [active, {...other, name: "renamed"}], [active, {...other, id: null}], [active, {...other, commit: "b".repeat(40)}],
    [active, {...other, state: "creating"}], [active, {...other, state: "removing"}], [active, {...other, state: "recovery"}]]) {
    assert.throws(() => removalRequest(original, target, inventory({...data, worktrees}), true), /changed/)
  }
  const switched = inventory({...data, active: other.name})
  assert.throws(() => removalRequest(original, target, switched, true))
})
