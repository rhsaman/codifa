import { useCallback, useEffect, useState } from 'react'
import {
  createPairCode,
  fetchFleetNodes,
  fetchFleetStatus,
  forgetNode,
  joinHub,
  leaveHub,
  type FleetNode,
  type FleetStatus,
} from '../../lib/fleet'

/** Settings → Fleet: this machine's role, the node roster, and pairing. */
export function FleetPanel() {
  const [status, setStatus] = useState<FleetStatus | null>(null)
  const [nodes, setNodes] = useState<FleetNode[]>([])
  const [code, setCode] = useState('')
  const [hub, setHub] = useState('')
  const [name, setName] = useState('')
  const [joinCode, setJoinCode] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [done, setDone] = useState('')

  const load = useCallback(() => {
    fetchFleetStatus()
      .then(setStatus)
      .catch((e: Error) => setError(e.message))
    fetchFleetNodes()
      .then((r) => setNodes(r.nodes))
      .catch(() => setNodes([]))
  }, [])

  useEffect(load, [load])

  async function mint() {
    setError('')
    setBusy(true)
    try {
      const r = await createPairCode()
      setCode(r.code)
      setDone(`Give this code to the node. It works once, for ${Math.round(r.ttlSeconds / 60)} minutes.`)
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }

  async function forget(node: string) {
    setBusy(true)
    try {
      await forgetNode(node)
      load()
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }

  async function join() {
    setError('')
    setBusy(true)
    try {
      const r = await joinHub(hub, name, joinCode)
      setDone(`This machine is now work node “${r.name}” of ${r.hub}.`)
      setJoinCode('')
      load()
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }

  async function leave() {
    setBusy(true)
    try {
      await leaveHub()
      setDone('This machine no longer dials a hub. Its own work is untouched.')
      load()
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      <div className="field">
        <div className="field-head">
          <label>This machine</label>
        </div>
        <div className="hint">
          {status === null
            ? 'Checking…'
            : status.role === 'hub'
              ? 'Hub: routes to its nodes. It holds no chats, keys or workspaces of its own.'
              : status.node
                ? `Work node “${status.node.name}” of ${status.node.hub} — ${status.connected ? 'connected' : 'offline, retrying'}. Its own work keeps running when the hub is off.`
                : 'Standalone: this machine answers on its own address and dials no hub.'}
        </div>
      </div>

      {status?.role === 'hub' && (
        <div className="field">
          <div className="field-head">
            <label>Nodes</label>
          </div>
          <div className="hint">
            A node dials out to this hub, so it needs no open port. Forget a node and its
            token stops working immediately.
          </div>
          {nodes.length === 0 && <div className="hint">No node has paired yet.</div>}
          {nodes.map((n) => (
            <div key={n.name} style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '4px 0' }}>
              <span>
                {n.name} <span className="hint">{n.online ? 'online' : 'offline'}</span>
              </span>
              <button type="button" className="btn" disabled={busy} onClick={() => void forget(n.name)}>
                Forget
              </button>
            </div>
          ))}
          <div style={{ marginTop: 8 }}>
            <button type="button" className="btn primary" disabled={busy} onClick={() => void mint()}>
              Pair a new node
            </button>
          </div>
          {code && (
            <div className="hint">
              Pairing code: <strong>{code}</strong>
            </div>
          )}
        </div>
      )}

      {status?.role !== 'hub' && (
        <div className="field">
          <div className="field-head">
            <label>Become a work node</label>
          </div>
          <div className="hint">
            This machine keeps its own chats, users and schedules; it only opens an outbound
            connection so a hub can reach it.
          </div>
          {status?.node && (
            <button type="button" className="btn" disabled={busy} onClick={() => void leave()}>
              Stop dialling the hub
            </button>
          )}
          {!status?.node && (
            <>
              <div className="field">
                <label>Hub address</label>
                <input value={hub} onChange={(e) => setHub(e.target.value)} placeholder="https://hub.example" />
              </div>
              <div className="field">
                <label>Node name</label>
                <input value={name} onChange={(e) => setName(e.target.value)} placeholder="mac-mini" />
              </div>
              <div className="field">
                <label>Pairing code</label>
                <input value={joinCode} onChange={(e) => setJoinCode(e.target.value)} />
              </div>
              <button type="button" className="btn primary" disabled={busy} onClick={() => void join()}>
                Pair
              </button>
            </>
          )}
        </div>
      )}

      {error && <div className="hint" style={{ color: 'var(--danger, #e5484d)' }}>{error}</div>}
      {done && <div className="hint">{done}</div>}
    </>
  )
}
