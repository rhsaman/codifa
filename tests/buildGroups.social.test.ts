import { check } from './helpers'
import { buildGroups } from '../src/components/Sidebar'

/** The customer-thread separation is BY ID, never by name: a business bucket
 *  keys on `social:<botId>` while workspaces key on the root path. Two
 *  entries sharing the same LABEL ("codifa") must never trade chats. */
const chats = [
  // A workspace chat of the "codifa" folder.
  { id: 'ws-chat', title: 'Workspace work', root: '/home/user/codifa', updatedAt: 10, createdAt: 10 },
  // A customer thread of the business ALSO named "codifa" — its row carries
  // the same root (the desk's active workspace) but the social tag wins.
  {
    id: 'soc-chat',
    title: '@customer',
    root: '/home/user/codifa',
    updatedAt: 20,
    createdAt: 20,
    social: { botId: 'sb-1', businessName: 'codifa' },
  },
]

const groups = buildGroups(
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  chats as any,
  [{ key: 'ws:/home/user/codifa', label: 'codifa', root: '/home/user/codifa' }],
  [],
  [],
)

const wsGroup = groups.find((g) => g.key === 'ws:/home/user/codifa')
const bizGroup = groups.find((g) => g.key === 'social:sb-1')

check(
  'the customer thread lives ONLY in its business bucket',
  !!bizGroup && bizGroup.chats.map((c) => c.id).join(',') === 'soc-chat',
  bizGroup?.chats.map((c) => c.id),
)

check(
  'the same-named workspace never shows the customer thread',
  !!wsGroup && wsGroup.chats.map((c) => c.id).join(',') === 'ws-chat',
  wsGroup?.chats.map((c) => c.id),
)

check(
  'the business bucket is labelled after the BUSINESS, not the root folder',
  bizGroup?.label === 'codifa' && bizGroup.root === null,
  bizGroup?.label,
)
