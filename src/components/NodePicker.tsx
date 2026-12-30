import { useEffect, useState } from 'react'
import { fetchFleetNodes, fetchFleetStatus, onWeb, selectNode, selectedNode, type FleetNode } from '../lib/fleet'

/** Which machine the app is talking to, when this install is a FLEET HUB.
 *
 * Renders nothing anywhere else: a standalone node is the machine itself and a
 * worker is reached directly, so there is no choice to offer. Picking a node is
 * a full navigation to `/n/<node>/`, not a state change: the node serves its
 * own frontend AND its own sign-in there, and its session cookie is scoped to
 * that prefix.
 */
export function NodePicker() {
  const [nodes, setNodes] = useState<FleetNode[] | null>(null)
  const [current] = useState(selectedNode())

  useEffect(() => {
    let alive = true
    fetchFleetStatus()
      .then((s) => {
        if (!alive || s.role !== 'hub') return
        return fetchFleetNodes().then((r) => {
          if (alive) setNodes(r.nodes)
        })
      })
      .catch(() => {})
    return () => {
      alive = false
    }
  }, [])

  if (!nodes || nodes.length === 0) return null

  return (
    <label className="sidebar-node-picker" title="Node this app is talking to">
      <span className="sr-only">Node</span>
      <select
        value={current}
        onChange={(e) => {
          const name = e.target.value
          if (onWeb) {
            // Navigation, not history state: the node serves its own frontend
            // and its own gate under its prefix.
            window.location.href = name ? `/n/${encodeURIComponent(name)}/` : '/'
            return
          }
          // The desktop window's address is always the Tauri origin, so the
          // choice is remembered and every loopback call carries the prefix.
          selectNode(name)
          window.location.reload()
        }}
      >
        <option value="">This machine (hub)</option>
        {nodes.map((n) => (
          <option key={n.name} value={n.name}>
            {n.name}
            {n.online ? '' : ' (offline)'}
          </option>
        ))}
      </select>
    </label>
  )
}
