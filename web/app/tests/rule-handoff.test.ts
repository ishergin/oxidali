import assert from 'node:assert/strict'
import test from 'node:test'

import { handOffRule, keyRuleSkeleton, ruleAddress, ruleSkeleton, takeRuleHandoff } from '../src/rule-handoff.js'
import { ruleCauseText } from '../src/screens/cluster-view.js'

test('Use in a rule names each cluster target in the rule language', () => {
  assert.equal(ruleAddress({ kind: 'channel', number: 3 }), 'cluster.channel(3)')
  assert.equal(ruleAddress({ kind: 'scene', number: 1 }), 'cluster.scene(1)')
  assert.equal(ruleAddress({ kind: 'lamp', node: 1, lamp: 6, adapter: 0 }), 'cluster.lamp(1, 6)')
  assert.equal(ruleAddress({ kind: 'lamp', node: 1, lamp: 6, adapter: 2 }), 'cluster.lamp(1, 6, adapter=2)')
  assert.equal(ruleAddress({ kind: 'input', node: 0, device: 3, instance: 0, adapter: 0 }), 'cluster.input(0, 3, 0)')
})

test('the skeleton carries a trigger the target accepts and a safe title', () => {
  assert.equal(
    ruleSkeleton({ kind: 'channel', number: 3 }, 'Hall "east"'),
    '# from Control → Cluster\nrule "Hall east" {\n  when cluster.channel(3) becomes any_on  # Hall "east"\n  do   log("TODO")\n}\n',
  )
  assert.match(ruleSkeleton({ kind: 'scene', number: 1 }, ''), /rule "cluster.scene\(1\)" \{\n  when cluster.scene\(1\) recalled\n/)
  assert.match(ruleSkeleton({ kind: 'channel', number: 4 }, ' Hall\n east '), /when cluster.channel\(4\) becomes any_on {2}# Hall east\n/)
  assert.match(ruleSkeleton({ kind: 'lamp', node: 1, lamp: 6, adapter: 0 }, 'Desk'), /when cluster.lamp\(1, 6\) turns on {2}# Desk\n/)
  assert.match(ruleSkeleton({ kind: 'input', node: 0, device: 3, instance: 0, adapter: 0 }, 'Button'), /when cluster.input\(0, 3, 0\) is short_press {2}# Button\n/)
  assert.match(ruleSkeleton({ kind: 'input', node: 0, device: 3, instance: 1, adapter: 0, type: 'occupancy' }, 'PIR'), /cluster.input\(0, 3, 1\) becomes occupied {2}# PIR\n/)
  assert.match(ruleSkeleton({ kind: 'input', node: 0, device: 3, instance: 2, adapter: 0, type: 'light_sensor' }, 'Lux'), /\.light crosses above 400 {2}# Lux\n/)
  assert.match(ruleSkeleton({ kind: 'input', node: 0, device: 3, instance: 3, adapter: 0, type: 'absolute_input' }, 'Knob'), /\.position changes {2}# Knob\n/)
})

test('a handed-off rule is taken once', () => {
  handOffRule('rule "x" {}')
  assert.equal(takeRuleHandoff(), 'rule "x" {}')
  assert.equal(takeRuleHandoff(), null)
})

test('a rule’s refusal cause is told in words; an unknown one is shown as it came', () => {
  assert.equal(ruleCauseText('cluster_off'), 'The cluster is off: turn it on in Cluster settings.')
  assert.equal(ruleCauseText('effect_budget'), 'The rule reached its limit of effects for one firing.')
  assert.equal(ruleCauseText('lamp_not_shared'), 'The lamp is not a cluster lamp of its node: other nodes do not command it.')
  assert.equal(ruleCauseText('something_new'), 'something_new')
})

test('a rule of a key starts from the event of that key', () => {
  const text = keyRuleSkeleton(5, 1, 'double_press', 'K2 · press "twice"')
  assert.equal(text, 'rule "K2 · press twice" {\n  when input(dev=5, inst=1) is double_press\n  do   log("TODO")\n}\n')
})
