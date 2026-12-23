"""Validate one post-change --ecs-audit capture with a loaded game."""
import sys
from itertools import combinations
from pathlib import Path
from ecs_audit import read, ordered_pairs

data = read(Path(sys.argv[1]))
names = {i:n.removeprefix('starforge_bevy::') for i,s,k,n in data['NAME']}
keys = {(s,k):i for i,s,k,n in data['NAME']}
ordered = ordered_pairs(data, keys)
edges = {(names[i], names[j]) for i,j in ordered}
required = [
    ('minimap::minimap_hotkey_system','minimap::prepare_minimap'),
    ('minimap::prepare_minimap','minimap::minimap_system'),
    ('flow::planet_switch_system','flow::ground_scene_visibility_system'),
    ('flow::save_system','flow::quit_to_menu_system'),
    ('codex::codex_hotkey_system','codex::codex_panel_system'),
    ('lod::hierarchical_lod_system','world::far_mesh_system'),
    ('lod::extract_terrain','lod::hierarchical_lod_system'),
    ('player::publish_view','minimap::prepare_minimap'),
    ('player::publish_view','world::far_mesh_system'),
    ('player::publish_view','achievements::stats_tick_system'),
    ('player::publish_view','ui::hud::hud_system'),
    ('player::hotbar_system','player::drop_selected'),
    ('player::drop_selected','player::mining_system'),
    ('player::mining_system','player::break_system'),
    ('player::break_system','player::placement_system'),
]
required.extend(('flow::quit_to_menu_system',n) for n in ['lod::hierarchical_lod_system','ui::egui_end_pass'])
for edge in required:
    assert edge in edges, edge
conflicts = {tuple(sorted((keys[s,a],keys[s,b]))) for s,a,b,_ in data['CONFLICT']
             if (s,a) in keys and (s,b) in keys}
blocked = conflicts | {tuple(sorted(edge)) for edge in ordered}
for a,b in [('ui::egui_end_pass','lod::hierarchical_lod_system'),
            ('ui::hud::hud_system','minimap::prepare_minimap')]:
    assert {a,b} <= set(names.values())
    assert all({names[i],names[j]}!={a,b} for i,j in blocked)
frames = 0
for state,frame,spans in data['FRAME']:
    if state != 'Playing':
        continue
    frames += 1
    for (i,start,end),(j,other,stop) in combinations(spans,2):
        if min(end,stop)>max(start,other):
            assert tuple(sorted((i,j))) not in blocked, (frame,names[i],names[j])
assert frames > 0
print(frames, 'Playing frames, required dependencies intact, no incompatible or ordered overlaps')
