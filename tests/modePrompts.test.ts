import assert from 'node:assert/strict'
import { migrateModePrompts } from '../src/lib/store/sanitize'
import { readModePrompt } from '../src/lib/modes'

const legacy = migrateModePrompts({
  chat: 'general ask',
  codewriter: 'old code build',
  plan: 'general plan',
  build: 'general build',
  'code:build': 'code build',
  coder: 'dropped',
})
assert.equal(legacy['chat:ask'], 'general ask')
assert.equal(legacy['code:build'], 'code build')
assert.equal(legacy['chat:plan'], 'general plan')
assert.equal(legacy['chat:build'], 'general build')
assert.equal(legacy.plan, undefined, 'a bare plan must not leak into code:plan')
assert.equal(legacy.build, undefined, 'a bare build must not leak into code:build')
assert.equal(legacy.chat, undefined)
assert.equal(legacy.codewriter, undefined)
assert.equal(legacy.coder, undefined)

const prompts = { 'chat:build': 'general', 'code:build': 'engineering' }
assert.equal(readModePrompt(prompts, 'chat', 'build'), 'general')
assert.equal(readModePrompt(prompts, 'code', 'build'), 'engineering')
assert.equal(readModePrompt(prompts, 'code', 'ask'), '')
assert.equal(readModePrompt(undefined, 'chat', 'ask'), '')

console.log('PASS mode prompts: personas stay independent')
