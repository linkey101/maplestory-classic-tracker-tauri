import { test } from 'node:test';
import assert from 'node:assert/strict';
import { normalizeConfig, defaultConfig } from '../frontend/src/config.ts';

// The TS normalize must agree with the Rust one (config.rs tests
// assert the same cases) and with Python's normalize_config.
test('config defaults match Python normalize_config', () => {
  const c = defaultConfig();
  assert.equal(c.settings.kill_mode, 'Estimated from monster EXP');
  assert.equal(c.settings.guide_build, 'il-standard');
  assert.equal(c.settings.auto_detect, true);
  assert.equal(c.settings.auto_meso, false);
  assert.equal(c.settings.update_notifications, true);
  assert.deepEqual(c.settings.quest_done, {});
  assert.equal(c.settings.last_known_level, 0);
  assert.deepEqual(c.fields, {});
  assert.deepEqual(c.regions_relative, {});
});

test('config repair drops corrupt fields, keeps good ones', () => {
  const c = normalizeConfig({
    settings: {
      guide_build: 42,
      auto_detect: 'yes',
      window_size: [5000, 900],
      window_pos: 'nowhere',
      last_known_level: 17,
      quest_done: { BadFrog: ['q2', 'q1', 'q1', 7] },
      custom_key: 'kept',
    },
    fields: { exp: 5807, bad: true },
    regions_relative: { exp: [0.1, 0.2, 0.3, 0.4], bad: [0.1, 0.2] },
  });
  assert.equal(c.settings.guide_build, 'il-standard');
  assert.equal(c.settings.auto_detect, false); // non-bool/number -> false
  assert.deepEqual(c.settings.window_size, [5000, 900]);
  assert.equal('window_pos' in c.settings, false);
  assert.equal(c.settings.last_known_level, 17);
  assert.deepEqual(c.settings.quest_done, { BadFrog: ['q1', 'q2'] });
  assert.equal(c.settings.custom_key, 'kept');
  assert.equal(c.fields.exp, '5807');
  assert.equal('bad' in c.fields, false);
  assert.deepEqual(c.regions_relative.exp, [0.1, 0.2, 0.3, 0.4]);
  assert.equal('bad' in c.regions_relative, false);
});

test('window size clamps like Python', () => {
  const c = normalizeConfig({ settings: { window_size: [10, 99999] } });
  assert.deepEqual(c.settings.window_size, [200, 20000]);
});

test('quest check-offs round-trip through normalize', () => {
  const c = normalizeConfig({ settings: { quest_done: { BadFrog: ['a', 'b'] } } });
  const again = normalizeConfig(JSON.parse(JSON.stringify(c)));
  assert.deepEqual(again.settings.quest_done, { BadFrog: ['a', 'b'] });
});
