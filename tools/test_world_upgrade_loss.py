#!/usr/bin/env python3
"""L2 world upgrade loss audit: verifies every input NBT leaf from BEFORE exists
in AFTER unless explicitly covered by the 26.4 upgrade allowlist, and checks
block_states equality plus entity, block-entity, POI, and inventory counts.

Usage:
  test_world_upgrade_loss.py BEFORE_WORLD AFTER_WORLD
  test_world_upgrade_loss.py --self-test
"""
import argparse
import collections
import gzip
import pathlib
import struct
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import anvil_dump  # noqa: E402

FLOWING_RENAMES = {
    'minecraft:flowing_water': 'minecraft:water',
    'minecraft:flowing_lava': 'minecraft:lava',
}
TICK_SKIP = {'DataVersion'}


def unwrap(v):
    """Unwrap anvil_dump typed scalar/array tuples into plain Python values."""
    if isinstance(v, tuple) and len(v) == 2 and isinstance(v[0], str) and len(v[0]) == 1:
        val = v[1]
        return list(val) if isinstance(val, list) else val
    if isinstance(v, list):
        return [unwrap(x) for x in v]
    if isinstance(v, dict):
        return {k: unwrap(val) for k, val in v.items()}
    return v


def norm_id(s):
    if not s:
        return ''
    s = str(s)
    return s if ':' in s else f'minecraft:{s}'


def dim_dirs(world: pathlib.Path) -> list[pathlib.Path]:
    dirs = [world]
    for name in ('DIM-1', 'DIM1'):
        d = world / name
        if d.is_dir():
            dirs.append(d)
    dims = world / 'dimensions'
    if dims.is_dir():
        for ns in sorted(dims.iterdir()):
            if ns.is_dir():
                for sub in sorted(ns.iterdir()):
                    if sub.is_dir() and sub not in dirs:
                        dirs.append(sub)
    return dirs


def walk_leaves(b_val, a_val, path: str, errors: list[str], *, fluid_tick: bool = False, skip_paths=()):
    """Require every key/index/leaf present in BEFORE to match in AFTER."""
    if path in skip_paths:
        return
    if isinstance(b_val, dict):
        if not isinstance(a_val, dict):
            errors.append(f'{path}: expected compound in after, got {type(a_val).__name__}')
            return
        for k, bv in b_val.items():
            sub = f'{path}.{k}'
            if sub in skip_paths:
                continue
            if k not in a_val:
                errors.append(f'{sub}: missing in after')
            else:
                walk_leaves(bv, a_val[k], sub, errors, fluid_tick=fluid_tick, skip_paths=skip_paths)
        return
    if isinstance(b_val, list):
        if not isinstance(a_val, list):
            errors.append(f'{path}: expected list in after, got {type(a_val).__name__}')
            return
        if len(b_val) != len(a_val):
            errors.append(f'{path}: list length changed ({len(b_val)} -> {len(a_val)})')
            return
        for idx, (bv, av) in enumerate(zip(b_val, a_val)):
            walk_leaves(bv, av, f'{path}[{idx}]', errors, fluid_tick=fluid_tick, skip_paths=skip_paths)
        return
    if b_val != a_val:
        if fluid_tick and path.endswith('.i') and FLOWING_RENAMES.get(b_val) == a_val:
            return
        errors.append(f'{path}: changed ({b_val!r} -> {a_val!r})')


def _audit_ticks(b_ticks, a_ticks, path: str, errors: list[str]):
    if not isinstance(b_ticks, list) or not isinstance(a_ticks, list):
        walk_leaves(b_ticks, a_ticks, path, errors, fluid_tick=True)
        return
    if len(b_ticks) != len(a_ticks):
        errors.append(f'{path}: count mismatch ({len(b_ticks)} -> {len(a_ticks)})')
        return
    key_fn = lambda t: (t.get('x'), t.get('y'), t.get('z'), t.get('t'), t.get('p')) if isinstance(t, dict) else str(t)
    for idx, (bt, at) in enumerate(zip(sorted(b_ticks, key=key_fn), sorted(a_ticks, key=key_fn))):
        walk_leaves(bt, at, f'{path}[{idx}]', errors, fluid_tick=True)


def audit_chunk(before_raw, after_raw, label: str = 'chunk') -> list[str]:
    """Audit one region chunk compound from BEFORE against AFTER."""
    errors: list[str] = []
    before = unwrap(before_raw)
    after = unwrap(after_raw)
    if not isinstance(before, dict) or not isinstance(after, dict):
        return [f'{label}: chunk root is not a compound']

    after_status = norm_id(after.get('status') or after.get('Status'))
    after_below_full = after_status != 'minecraft:full'

    # 1. Sections indexed by Y: block_states must be equal, biomes -> noise_biomes or biomes, light drops only below full.
    b_secs = {s['Y']: s for s in before.get('sections', []) if isinstance(s, dict) and 'Y' in s}
    a_secs = {s['Y']: s for s in after.get('sections', []) if isinstance(s, dict) and 'Y' in s}
    for y, bsec in sorted(b_secs.items()):
        sp = f'{label}.sections[{y}]'
        if y not in a_secs:
            errors.append(f'{sp}: missing in after')
            continue
        asec = a_secs[y]
        if 'block_states' in bsec:
            if bsec.get('block_states') != asec.get('block_states'):
                errors.append(f'{sp}.block_states: mismatch')
        if 'biomes' in bsec:
            if 'noise_biomes' in asec:
                if asec['noise_biomes'] != bsec['biomes']:
                    errors.append(f'{sp}.noise_biomes: mismatch vs input biomes')
            elif 'biomes' not in asec:
                errors.append(f'{sp}.biomes: missing (neither biomes nor noise_biomes in after)')
        for lt in ('BlockLight', 'SkyLight'):
            if lt in bsec and lt not in asec and not after_below_full:
                errors.append(f'{sp}.{lt}: dropped on full chunk')
        for key, val in bsec.items():
            if key in ('Y', 'block_states', 'biomes', 'BlockLight', 'SkyLight'):
                continue
            if key not in asec:
                errors.append(f'{sp}.{key}: missing in after')
            else:
                walk_leaves(val, asec[key], f'{sp}.{key}', errors)

    # 2. Block entities: count, (id, x, y, z) set, and per-BE leaves.
    b_bes = [be for be in before.get('block_entities', []) if isinstance(be, dict)]
    a_bes = [be for be in after.get('block_entities', []) if isinstance(be, dict)]
    b_ids = collections.Counter((be.get('id'), be.get('x'), be.get('y'), be.get('z')) for be in b_bes)
    a_ids = collections.Counter((be.get('id'), be.get('x'), be.get('y'), be.get('z')) for be in a_bes)
    if b_ids != a_ids:
        errors.append(f'{label}.block_entities: count/id mismatch ({sum(b_ids.values())} -> {sum(a_ids.values())})')
    else:
        a_by_pos = {(be.get('x'), be.get('y'), be.get('z'), be.get('id')): be for be in a_bes}
        for be in b_bes:
            pos_id = (be.get('x'), be.get('y'), be.get('z'), be.get('id'))
            if pos_id in a_by_pos:
                walk_leaves(be, a_by_pos[pos_id], f'{label}.block_entities.{pos_id[:3]}', errors)

    # 3. Fluid ticks (chunk + UpgradeData.neighbor_fluid_ticks).
    if 'fluid_ticks' in before:
        if 'fluid_ticks' not in after:
            errors.append(f'{label}.fluid_ticks: missing in after')
        else:
            _audit_ticks(before['fluid_ticks'], after['fluid_ticks'], f'{label}.fluid_ticks', errors)

    # 4. Top-level keys & allowlist.
    handled = {'sections', 'block_entities', 'fluid_ticks', 'DataVersion', 'blending_data'}
    for key, bval in before.items():
        if key in handled:
            continue
        p = f'{label}.{key}'
        if key == 'Status':
            old_s = norm_id(bval)
            retrogen = after.get('retrogen') if isinstance(after.get('retrogen'), dict) else {}
            target_s = norm_id(retrogen.get('target_status')) if after_status == 'minecraft:noise_biomes' else ''
            if after_status != old_s and target_s != old_s:
                errors.append(f'{p}: incompatible status {bval!r} -> {after_status!r} (retrogen={retrogen!r})')
            continue
        if key == 'below_zero_retrogen':
            if 'retrogen' not in after and 'below_zero_retrogen' not in after:
                errors.append(f'{p}: missing retrogen in after')
            continue
        if key in ('Heightmaps', 'isLightOn'):
            if key not in after:
                if not after_below_full:
                    errors.append(f'{p}: dropped on full chunk')
            elif not after_below_full and key == 'isLightOn' and after[key] != bval:
                errors.append(f'{p}: changed on full chunk ({bval!r} -> {after[key]!r})')
            continue
        if key == 'UpgradeData':
            if 'UpgradeData' not in after or not isinstance(after['UpgradeData'], dict):
                errors.append(f'{p}: missing in after')
            elif isinstance(bval, dict):
                if 'neighbor_fluid_ticks' in bval:
                    if 'neighbor_fluid_ticks' not in after['UpgradeData']:
                        errors.append(f'{p}.neighbor_fluid_ticks: missing in after')
                    else:
                        _audit_ticks(bval['neighbor_fluid_ticks'], after['UpgradeData']['neighbor_fluid_ticks'],
                                     f'{p}.neighbor_fluid_ticks', errors)
                walk_leaves(bval, after['UpgradeData'], p, errors, skip_paths=(f'{p}.neighbor_fluid_ticks',))
            continue
        if key not in after:
            errors.append(f'{p}: missing in after')
        else:
            walk_leaves(bval, after[key], p, errors)

    return errors


def audit_entity_chunk(before_raw, after_raw, label: str = 'entities') -> list[str]:
    errors: list[str] = []
    before, after = unwrap(before_raw), unwrap(after_raw)
    if not isinstance(before, dict) or not isinstance(after, dict):
        return [f'{label}: not a compound']
    b_ents = [e for e in before.get('Entities', []) if isinstance(e, dict)]
    a_ents = [e for e in after.get('Entities', []) if isinstance(e, dict)]
    b_counts = collections.Counter(e.get('id') for e in b_ents)
    a_counts = collections.Counter(e.get('id') for e in a_ents)
    if b_counts != a_counts:
        errors.append(f'{label}: entity count/id mismatch ({len(b_ents)} -> {len(a_ents)})')
        return errors
    a_by_uuid = {tuple(e['UUID']): e for e in a_ents if isinstance(e.get('UUID'), list)}
    for i, be in enumerate(b_ents):
        u = tuple(be['UUID']) if isinstance(be.get('UUID'), list) else None
        ae = a_by_uuid.get(u) if u in a_by_uuid else (a_ents[i] if i < len(a_ents) else None)
        if ae is not None:
            walk_leaves(be, ae, f'{label}.Entities[{i}]', errors)
    return errors


def audit_poi_chunk(before_raw, after_raw, label: str = 'poi') -> list[str]:
    errors: list[str] = []
    before, after = unwrap(before_raw), unwrap(after_raw)
    if not isinstance(before, dict) or not isinstance(after, dict):
        return [f'{label}: not a compound']
    b_secs = before.get('Sections', {})
    a_secs = after.get('Sections', {})
    for sy, bsec in b_secs.items():
        if sy not in a_secs:
            errors.append(f'{label}.Sections.{sy}: missing in after')
            continue
        b_recs = bsec.get('Records', []) if isinstance(bsec, dict) else []
        a_recs = a_secs[sy].get('Records', []) if isinstance(a_secs[sy], dict) else []
        b_types = collections.Counter(r.get('type') for r in b_recs if isinstance(r, dict))
        a_types = collections.Counter(r.get('type') for r in a_recs if isinstance(r, dict))
        if b_types != a_types:
            errors.append(f'{label}.Sections.{sy}.Records: POI count/type mismatch ({sum(b_types.values())} -> {sum(a_types.values())})')
    return errors


def audit_dat(before_raw, after_raw, rel: str) -> list[str]:
    errors: list[str] = []
    before, after = unwrap(before_raw), unwrap(after_raw)
    skip = (
        f'{rel}.DataVersion',
        f'{rel}.Data.DataVersion',
        f'{rel}.Data.Version',
        f'{rel}.Data.LastPlayed',
    )
    walk_leaves(before, after, rel, errors, skip_paths=skip)
    if rel.startswith('players/') and isinstance(before, dict) and isinstance(after, dict):
        for inv_key in ('Inventory', 'EnderItems'):
            b_items = [x for x in before.get(inv_key, []) if isinstance(x, dict)]
            a_items = [x for x in after.get(inv_key, []) if isinstance(x, dict)]
            if collections.Counter(x.get('id') for x in b_items) != collections.Counter(x.get('id') for x in a_items):
                errors.append(f'{rel}.{inv_key}: item count/id mismatch ({len(b_items)} -> {len(a_items)})')
    return errors


def audit_world(before_dir: pathlib.Path, after_dir: pathlib.Path) -> list[str]:
    errors: list[str] = []
    if not before_dir.exists() or not after_dir.exists():
        return ['before or after world directory does not exist']
    for dim in dim_dirs(before_dir):
        rel_dim = dim.relative_to(before_dir)
        after_dim = after_dir / rel_dim
        for folder, fn in (('region', audit_chunk), ('entities', audit_entity_chunk), ('poi', audit_poi_chunk)):
            bf = dim / folder
            if not bf.is_dir():
                continue
            for mca in sorted(bf.glob('r.*.*.mca')):
                target_mca = after_dim / folder / mca.name
                if not target_mca.is_file():
                    errors.append(f'{rel_dim.as_posix()}/{folder}/{mca.name}: missing in after')
                    continue
                b_chunks = anvil_dump.region_chunks(str(mca))
                a_chunks = anvil_dump.region_chunks(str(target_mca))
                for pos, b_tag in sorted(b_chunks.items()):
                    label = f'{rel_dim.as_posix()}/{folder}/{mca.name}{pos}'
                    if pos not in a_chunks:
                        errors.append(f'{label}: chunk missing in after')
                    else:
                        errors.extend(fn(b_tag, a_chunks[pos], label))
    for pattern in ('level.dat', 'data/**/*.dat', 'players/**/*.dat'):
        for b_file in sorted(before_dir.glob(pattern)):
            rel = b_file.relative_to(before_dir).as_posix()
            a_file = after_dir / rel
            if not a_file.is_file():
                errors.append(f'{rel}: missing in after')
            else:
                errors.extend(audit_dat(anvil_dump.read_dat(str(b_file)), anvil_dump.read_dat(str(a_file)), rel))
    return errors


def _write_test_nbt_dat(path: pathlib.Path, fields: dict):
    """Write minimal gzipped named-root NBT compound readable by anvil_dump.read_dat."""
    def enc_str(s: str) -> bytes:
        b = s.encode('utf-8')
        return struct.pack('>H', len(b)) + b

    def enc_compound(d: dict) -> bytes:
        buf = bytearray()
        for k, v in d.items():
            if isinstance(v, dict):
                buf.append(10)
                buf.extend(enc_str(k))
                buf.extend(enc_compound(v))
            elif isinstance(v, str):
                buf.append(8)
                buf.extend(enc_str(k))
                buf.extend(enc_str(v))
            elif isinstance(v, int):
                buf.append(3)
                buf.extend(enc_str(k))
                buf.extend(struct.pack('>i', v))
        buf.append(0)
        return bytes(buf)

    payload = b'\x0a\x00\x00' + enc_compound(fields)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(gzip.compress(payload))


def self_test():
    print('Running test_world_upgrade_loss.py self-test...')
    b_chunk = {
        'DataVersion': 5023,
        'Status': 'minecraft:full',
        'isLightOn': ('b', 1),
        'Heightmaps': {'WORLD_SURFACE': ('L', [0] * 37)},
        'structures': {'References': {}, 'starts': {}},
        'sections': [{
            'Y': ('b', 0),
            'block_states': {'palette': [{'Name': 'minecraft:stone'}]},
            'biomes': {'palette': ['minecraft:plains']},
            'SkyLight': ('B', [15] * 2048),
        }],
        'block_entities': [{
            'id': 'minecraft:chest', 'x': 0, 'y': 64, 'z': 0,
            'Items': [{'Slot': ('b', 0), 'id': 'minecraft:golden_apple', 'count': 1,
                       'components': {'minecraft:consumable': {}}}]
        }],
        'fluid_ticks': [{'i': 'minecraft:flowing_water', 'x': 1, 'y': 65, 'z': 1, 't': 2, 'p': 0}],
        'UpgradeData': {'neighbor_fluid_ticks': [{'i': 'minecraft:flowing_lava', 'x': 2, 'y': 65, 'z': 2, 't': 1, 'p': 0}]},
    }
    a_chunk = {
        'DataVersion': 5134,
        'status': 'minecraft:noise_biomes',
        'retrogen': {'target_status': 'minecraft:full', 'statuses_to_rerun': ['minecraft:biomes'], 'has_below_zero_retrogen': ('b', 0)},
        'blending_data': {'min_section': -4, 'max_section': 20},
        'structures': {'References': {}, 'starts': {}},
        'sections': [{
            'Y': ('b', 0),
            'block_states': {'palette': [{'Name': 'minecraft:stone'}]},
            'noise_biomes': {'palette': ['minecraft:plains']},
        }],
        'block_entities': [{
            'id': 'minecraft:chest', 'x': 0, 'y': 64, 'z': 0,
            'Items': [{'Slot': ('b', 0), 'id': 'minecraft:golden_apple', 'count': 1,
                       'components': {'minecraft:consumable': {'sound': 'minecraft:entity.generic.eat'}}}]
        }],
        'fluid_ticks': [{'i': 'minecraft:water', 'x': 1, 'y': 65, 'z': 1, 't': 2, 'p': 0}],
        'UpgradeData': {'neighbor_fluid_ticks': [{'i': 'minecraft:lava', 'x': 2, 'y': 65, 'z': 2, 't': 1, 'p': 0}]},
    }
    errs = audit_chunk(b_chunk, a_chunk, 'valid')
    assert errs == [], f'valid 26.3->26.4 failed: {errs}'
    print('  [1/7] valid 26.3->26.4 upgrade passed')

    bad_blocks = dict(a_chunk)
    bad_blocks['sections'] = [{'Y': ('b', 0), 'block_states': {'palette': [{'Name': 'minecraft:dirt'}]}, 'noise_biomes': {'palette': ['minecraft:plains']}}]
    errs = audit_chunk(b_chunk, bad_blocks, 'bad_blocks')
    assert errs and any('block_states' in e for e in errs), f'expected block_states error, got {errs}'
    print('  [2/7] modified block_states detected')

    bad_be = dict(a_chunk, block_entities=[])
    errs = audit_chunk(b_chunk, bad_be, 'bad_be')
    assert errs and any('block_entities' in e for e in errs), f'expected block_entities error, got {errs}'
    print('  [3/7] dropped block_entity detected')

    b_custom = dict(b_chunk, CustomSecretLeaf=123)
    errs = audit_chunk(b_custom, a_chunk, 'bad_leaf')
    assert errs and any('CustomSecretLeaf' in e for e in errs), f'expected CustomSecretLeaf error, got {errs}'
    print('  [4/7] dropped un-allowlisted leaf detected')

    a_full = dict(a_chunk, status='minecraft:full')
    a_full.pop('retrogen')
    errs = audit_chunk(b_chunk, a_full, 'bad_full')
    assert errs and any('Heightmaps' in e for e in errs) and any('SkyLight' in e for e in errs), f'expected Heightmaps/SkyLight error on full chunk, got {errs}'
    print('  [5/7] dropped Heightmaps/SkyLight on full chunk detected')

    ent_errs = audit_entity_chunk({'Entities': [{'id': 'minecraft:pig'}]}, {'Entities': []}, 'ent')
    poi_errs = audit_poi_chunk({'Sections': {'0': {'Records': [{'type': 'minecraft:home'}]}}}, {'Sections': {'0': {'Records': []}}}, 'poi')
    inv_errs = audit_dat({'Inventory': [{'id': 'minecraft:apple', 'count': 1}], 'EnderItems': []}, {'Inventory': [], 'EnderItems': []}, 'players/a.dat')
    assert ent_errs and poi_errs and inv_errs, (ent_errs, poi_errs, inv_errs)
    print('  [6/7] entity, POI, and inventory loss checks detected')

    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        b_dir, a_dir = root / 'before', root / 'after'
        _write_test_nbt_dat(b_dir / 'level.dat', {'Data': {'DataVersion': 5023, 'LastPlayed': 100, 'LevelName': 'Test'}})
        _write_test_nbt_dat(a_dir / 'level.dat', {'Data': {'DataVersion': 5134, 'LastPlayed': 200, 'LevelName': 'Test'}})
        assert audit_world(b_dir, a_dir) == []
        _write_test_nbt_dat(a_dir / 'level.dat', {'Data': {'DataVersion': 5134, 'LastPlayed': 200}})
        w_errs = audit_world(b_dir, a_dir)
        assert w_errs and any('LevelName' in e for e in w_errs), w_errs
    print('  [7/7] audit_world level.dat real NBT read & leaf check passed')
    print('All 7 self-test suites passed.')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--self-test', action='store_true', help='run built-in unit self-tests')
    parser.add_argument('before', type=pathlib.Path, nargs='?')
    parser.add_argument('after', type=pathlib.Path, nargs='?')
    args = parser.parse_args()

    if args.self_test:
        self_test()
        sys.exit(0)
    if not args.before or not args.after:
        parser.error('either --self-test or both BEFORE_WORLD and AFTER_WORLD are required')
    errs = audit_world(args.before, args.after)
    if errs:
        for e in errs:
            print(e, file=sys.stderr)
        print(f'L2 loss audit FAILED ({len(errs)} issues)', file=sys.stderr)
        sys.exit(1)
    print('L2 loss audit passed.')


if __name__ == '__main__':
    main()
