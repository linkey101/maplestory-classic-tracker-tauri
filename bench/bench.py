import json, pathlib, time
root = pathlib.Path(__file__).parent.parent / 'frontend' / 'public' / 'data'
def timeit(label, fn):
    t = time.perf_counter(); r = fn()
    print(f"{label}: {(time.perf_counter() - t) * 1000:.1f} ms ({r})")
state = {}
def load():
    state['guide'] = json.loads((root / 'guide-data.json').read_text())
    state['monsters'] = json.loads((root / 'monsters.json').read_text())['monsters']
    return f"{len(state['guide']['builds'])} builds, {len(state['monsters'])} monsters"
timeit('Python load guide+monsters JSON', load)
timeit('Python finder search x1000', lambda: sum(
    len([m for m in state['monsters'] if 'mushroom' in m['name'].lower()]) for _ in range(1000)))
