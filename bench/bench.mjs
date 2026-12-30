import { readFileSync } from 'node:fs';
import { parsePickupLine, levelFromExpPercent } from '../frontend/src/core.ts';
const time = (label, fn) => { const t = performance.now(); const r = fn(); console.log(`${label}: ${(performance.now() - t).toFixed(1)} ms (${r})`); };
let guide, monsters;
time('JS load guide+monsters JSON', () => {
  guide = JSON.parse(readFileSync(new URL('../frontend/public/data/guide-data.json', import.meta.url)));
  monsters = JSON.parse(readFileSync(new URL('../frontend/public/data/monsters.json', import.meta.url))).monsters;
  return `${guide.builds.length} builds, ${monsters.length} monsters`;
});
time('JS finder search x1000', () => {
  let n = 0;
  for (let i = 0; i < 1000; i++) n += monsters.filter(m => m.name.toLowerCase().includes('mushroom')).length;
  return n;
});
time('JS parse pickup x100k', () => {
  let n = 0;
  for (let i = 0; i < 100000; i++) if (parsePickupLine('You have gained mesos (+24)')) n++;
  return n;
});
time('JS validate EXP reading x10k', () => {
  let n = 0;
  for (let i = 0; i < 10000; i++) if (levelFromExpPercent(5807, 52.60)) n++;
  return n;
});
