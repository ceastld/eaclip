"""Frozen eaclip release plans, read-only checks and explicit V2 action updates.

Only Python's standard library is needed. Normal stdout is one compact JSON record;
large evidence stays in the selected plan directory, never in an agent response.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib
import uuid

ROOT = Path(__file__).resolve().parents[2]
PROFILE = 'host/release-profile.json'
RUST_ACTIONS = {'eaclip/clipboard': 'clip toggle'}
APP_GATES = ('source-and-version', 'executable-identity', 'payload-and-zip-sha256',
             'native-runtime', 'original-zip-antivirus')
GATES = (*APP_GATES, 'official-launcher-availability')
EXTERNAL = {
    'full': ('source-tests', 'antivirus', 'runtime', 'github-release', 'update-feed'),
    'actions': ('official-dependencies', 'account-sync', 'runtime'),
    'dependencies': ('antivirus', 'official-launcher-availability', 'dependency-distribution'),
}


class ReleaseError(ValueError):
    pass


def digest_bytes(value: bytes) -> str:
    return hashlib.sha256(value).hexdigest()


def digest_json(value) -> str:
    return digest_bytes(json.dumps(value, ensure_ascii=False, sort_keys=True,
                                  separators=(',', ':')).encode('utf-8'))


def digest_file(path: Path) -> str:
    with available(path).open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def available(path: Path) -> Path:
    """Inspect explicitly named ancestors before opening a possible cloud placeholder."""
    path = Path(os.path.abspath(path))
    if path.drive.startswith('\\\\') or any(re.match(r'(?i)^(onedrive.*|dropbox|icloud.*)$', p)
                                                for p in path.parts):
        raise ReleaseError(f'Cloud/network paths are not release inputs: {path}')
    for item in (*reversed(path.parents), path):
        if item.exists() or item.is_symlink():
            attributes = getattr(item.lstat(), 'st_file_attributes', 0)
            if item.is_symlink() or attributes & 0x441400:
                raise ReleaseError(f'Unavailable, placeholder or linked release path: {item}')
    return path


def read_json(path):
    return json.loads(available(Path(path)).read_text(encoding='utf-8-sig'))


def write_json(path: Path, value):
    with available(path).open('x', encoding='utf-8', newline='\n') as stream:
        json.dump(value, stream, ensure_ascii=False, indent=2)
        stream.write('\n')


def git(root: Path, *arguments, optional=False):
    result = subprocess.run(['git', '-C', str(root), *arguments], capture_output=True,
                            text=True, encoding='utf-8', errors='strict', shell=False)
    if result.returncode:
        if optional:
            return None
        raise ReleaseError('Cannot read the selected Git source: ' + result.stderr.strip())
    return result.stdout.rstrip('\n')


def registry_entries(path: Path):
    """The workspace's documented flat YAML subset; reject ambiguous identities."""
    entries, section, key = {}, '', ''
    for line in available(path).read_text(encoding='utf-8-sig').splitlines():
        if not line.strip() or line.lstrip().startswith('#'):
            continue
        if match := re.fullmatch(r'([\w-]+):\s*', line):
            section, key = match[1], ''
        elif match := re.fullmatch(r'  ([\w/-]+):\s*', line):
            key = section + '/' + match[1]
            if key in entries:
                raise ReleaseError(f'Duplicate registry key: {key}')
            entries[key] = {}
        elif match := re.fullmatch(r'    (\w+):\s*(.*?)\s*', line):
            if not key or match[1] in entries[key]:
                raise ReleaseError('Ambiguous publish registry field.')
            entries[key][match[1]] = match[2].strip('"\'')
        else:
            raise ReleaseError('Unsupported publish registry syntax; use the flat YAML subset.')
    return entries


def load_profile(root=ROOT):
    profile = read_json(root / PROFILE)
    if (profile.get('schemaVersion') != 1 or profile.get('product') != 'rust-gpui'
            or profile.get('renderer') != 'gpui' or profile.get('gateSet') != 'rust-gpui-v1'
            or profile.get('sourceRepository') != 'ceastld/eaclip'
            or profile.get('releaseRepository') != 'ceastld/eaclip'
            or profile.get('workflow') != 'rust-release.yml'):
        raise ReleaseError('Unsupported Rust release profile or publication target.')
    supported = {'x64': ('x86_64-pc-windows-msvc', 'cea.cliphost.rust'),
                 'arm64': ('aarch64-pc-windows-msvc', 'cea.cliphost.rust.arm64')}
    architectures = profile.get('architectures', [])
    if (not architectures or len({a.get('name') for a in architectures}) != len(architectures)
            or any((a.get('target'), a.get('packageName')) != supported.get(a.get('name'))
                   for a in architectures)):
        raise ReleaseError('The Rust release profile requires unique supported native architectures.')
    if profile['publicNotesPattern'] != 'release-notes/rust-v{version}.md':
        raise ReleaseError('Rust releases require the explicit public Rust notes pattern.')
    if (profile['tagPattern'] != 'rust-v{version}' or profile['versionSource'] != 'host/Cargo.toml'
            or profile['launcherCompatibilityFile'] != 'host/launcher-compatibility.json'
            or profile['defaultActions'] != [dict(key=key, command=value) for key, value in RUST_ACTIONS.items()]):
        raise ReleaseError('Rust source, tag and default action scope must match the supported product contract.')
    return profile


def inside_scratch(root: Path, path: Path):
    path = available(path)
    if not path.resolve().is_relative_to((root / '.tmp').resolve()):
        raise ReleaseError('Plan and check outputs must stay under this repository .tmp/.')
    return path


def source_profile(root: Path, commit: str, profile: dict):
    """Freeze paths from the selected Git tree, including pre-rename releases."""
    layouts = git(root, 'ls-tree', '-d', '--name-only', commit, '--',
                  'host', 'host-tauri').splitlines()
    if len(layouts) != 1 or layouts[0] not in ('host', 'host-tauri'):
        raise ReleaseError('Selected source must contain exactly one host or host-tauri workspace.')
    return dict(profile, versionSource=layouts[0] + '/Cargo.toml',
                launcherCompatibilityFile=layouts[0] + '/launcher-compatibility.json')


def make_plan(*, root=ROOT, scope='full', source_ref='HEAD', version=None, notes_file=None,
              output_directory=None, action_keys=None):
    root = Path(root).resolve()
    if scope not in EXTERNAL:
        raise ReleaseError('Unsupported release scope.')
    profile = load_profile(root)
    commit = git(root, 'rev-parse', '--verify', source_ref + '^{commit}')
    profile = source_profile(root, commit, profile)
    manifest = tomllib.loads(git(root, 'show', commit + ':' + profile['versionSource']))
    source_version = manifest['workspace']['package']['version']
    if not re.fullmatch(r'\d+\.\d+\.\d+', source_version) or version and version != source_version:
        raise ReleaseError('Version must match the selected source commit, without an automatic bump.')
    version = source_version
    notes_path = profile['publicNotesPattern'].format(version=version)
    if notes_file:
        named_notes = available(Path(notes_file))
        notes = named_notes.read_text(encoding='utf-8-sig')
        notes_origin = {'kind': 'explicit-file', 'path': str(named_notes)}
    else:
        # Pre-migration tags kept the release input in a separate subdirectory.
        historical_pattern = 'release-notes/public/rust-v{version}.md'
        historical_path = historical_pattern.format(version=version)
        notes = git(root, 'show', commit + ':' + historical_path, optional=True)
        if notes is None:
            notes = git(root, 'show', commit + ':' + notes_path)
        else:
            profile['publicNotesPattern'] = historical_pattern
            notes_path = historical_path
        notes += '\n'
        notes_origin = {'kind': 'git', 'path': notes_path, 'commit': commit}
    heading = next((line for line in notes.splitlines() if line.startswith('#')), '')
    if (not notes.strip() or not re.search(r'(?<![\d.])' + re.escape(version) + r'(?![\d.])', heading)
            or not re.search(r'^[-*]\s+\S', notes, re.M)):
        raise ReleaseError('Public notes need the selected version heading and reviewed bullet points.')
    compat = json.loads(git(root, 'show', commit + ':' + profile['launcherCompatibilityFile']))
    for value in compat.values():
        if not isinstance(value, str) or not re.fullmatch(r'\d+\.\d+\.\d+\.\d+', value):
            raise ReleaseError('Invalid frozen launcher compatibility version.')
    definitions = {item['key']: item for item in profile['defaultActions']}
    selected = []
    if scope == 'actions':
        selected = list(action_keys) if action_keys is not None else list(definitions)
        if not selected or len(selected) != len(set(selected)) or set(selected) - definitions.keys():
            raise ReleaseError('Select a nonempty action scope from the current Rust profile.')
    elif action_keys is not None:
        raise ReleaseError('Action selection requires --scope actions.')
    registry = {}
    if selected:
        registry_path = root / profile['actionRegistry']
        if not registry_path.exists():
            # A managed checkout shares Git objects with the primary checkout;
            # its sibling workspace remains beside that primary repository.
            common = Path(git(root, 'rev-parse', '--path-format=absolute', '--git-common-dir'))
            registry_path = common.parent / profile['actionRegistry']
        registry = registry_entries(registry_path)
    actions = []
    for key in selected:
        if key not in registry:
            raise ReleaseError(f'Missing registered Rust action: {key}')
        entry = registry[key]
        for field in ('actionId', 'sharedActionId', 'v2ActionId', 'v2SharedActionId'):
            if field.startswith('v2') and field not in entry:
                continue
            try:
                if str(uuid.UUID(entry[field])) != entry[field].lower():
                    raise ValueError()
            except (ValueError, KeyError) as error:
                raise ReleaseError(f'Invalid {field} for {key}') from error
        actions.append(dict(key=key, title=entry['title'], actionId=entry['actionId'],
                            sharedActionId=entry['sharedActionId'], command=definitions[key]['command'],
                            v2ActionId=entry.get('v2ActionId', entry['actionId']),
                            v2SharedActionId=entry.get('v2SharedActionId', entry['sharedActionId']),
                            minimumLauncherVersion=max(compat.values(), key=lambda v: tuple(map(int, v.split('.'))))))
    for field in ('actionId', 'sharedActionId', 'v2ActionId', 'v2SharedActionId'):
        if len({item[field].lower() for item in actions}) != len(actions):
            raise ReleaseError('Two release actions point to the same identity.')
    tag = profile['tagPattern'].format(version=version)
    tag_commit = git(root, 'rev-parse', '--verify', 'refs/tags/' + tag + '^{commit}', optional=True)
    plan = dict(schemaVersion=1, product='rust-gpui', scope=scope, repoRoot=str(root),
                version=version, hostVersion=version + '.0', sourceCommit=commit, tag=tag,
                tagCommitAtPlan=tag_commit, sourceTagMatchedAtPlan=tag_commit == commit,
                profile=profile, profileSha256=digest_json(profile),
                launcherCompatibility=compat, actions=actions,
                notes=dict(file='public-notes.md', origin=notes_origin,
                           sha256=digest_bytes(notes.encode('utf-8'))),
                gates=list(APP_GATES if scope == 'full' else GATES), externalStages=list(EXTERNAL[scope]))
    plan['planId'] = digest_json(plan)
    directory = inside_scratch(root, Path(output_directory) if output_directory else
                               root / profile['stateRoot'] / (version + '-' + scope))
    directory.mkdir(parents=True, exist_ok=False)
    (directory / 'public-notes.md').write_text(notes, encoding='utf-8', newline='\n')
    write_json(directory / 'plan.json', plan)
    return plan, directory / 'plan.json'


def load_plan(path, root=ROOT):
    path = inside_scratch(Path(root).resolve(), Path(path))
    plan = read_json(path)
    frozen = dict(plan)
    plan_id = frozen.pop('planId', None)
    scope = plan.get('scope')
    gates = [list(GATES)]
    if scope == 'full':
        # Previously frozen application plans included the optional Quicker gate.
        gates.append(list(APP_GATES))
    if (plan.get('schemaVersion') != 1 or plan.get('product') != 'rust-gpui'
            or scope not in tuple(EXTERNAL)
            or plan_id != digest_json(frozen) or plan.get('profileSha256') != digest_json(plan['profile'])
            or Path(plan['repoRoot']).resolve() != Path(root).resolve()
            or plan.get('gates') not in gates):
        raise ReleaseError('Frozen plan identity or content changed. Create a new plan after review.')
    if plan['notes']['file'] != 'public-notes.md':
        raise ReleaseError('Unexpected frozen notes path.')
    notes = available(path.parent / plan['notes']['file']).read_bytes()
    if digest_bytes(notes) != plan['notes']['sha256']:
        raise ReleaseError('Frozen public notes changed. Do not resume with different release inputs.')
    return plan, path


def input_stamp(paths):
    return [dict(path=str(available(Path(path))), sha256=digest_file(Path(path)))
            for path in paths]


def check_directory(plan_path, kind):
    directory = plan_path.parent / 'checks' / kind / (datetime.now(timezone.utc).strftime('%Y%m%dT%H%M%S%fZ')
                                                    + '-' + uuid.uuid4().hex[:8])
    available(directory).mkdir(parents=True, exist_ok=False)
    return directory


def verify_assets(plan_path, asset_directory, *, remote=False, root=ROOT):
    from rust_release_assets import validate_local_assets, verify_remote_release
    plan, plan_path = load_plan(plan_path, root)
    if plan['scope'] != 'full':
        raise ReleaseError('GitHub asset verification belongs to full plans; dependency ZIPs use their own frozen receipts.')
    directory = check_directory(plan_path, 'remote-assets' if remote else 'local-assets')
    try:
        assets = available(Path(asset_directory))
        inputs = input_stamp(sorted(assets.iterdir()))
        architectures = tuple(a['name'] for a in plan['profile']['architectures'])
        if remote:
            result = verify_remote_release(plan['version'], assets,
                                           repository=plan['profile']['releaseRepository'],
                                           expected_draft=False, output_directory=directory / 'remote',
                                           architectures=architectures)
        else:
            result = validate_local_assets(plan['version'], assets, architectures=architectures)
        if input_stamp(sorted(assets.iterdir())) != inputs:
            raise ReleaseError('Frozen assets changed while the check was running.')
        record = dict(schemaVersion=1, planId=plan['planId'], status='verified', inputs=inputs,
                      kind='remote-assets' if remote else 'local-assets', result=result)
        write_json(directory / 'result.json', record)
    except Exception as error:
        write_json(directory / 'result.json', dict(planId=plan['planId'], status='failed',
                                                  kind='remote-assets' if remote else 'local-assets',
                                                  error=str(error)))
        raise ReleaseError(f'Asset check failed; evidence: {directory / "result.json"}: {error}') from error
    return dict(status='verified', kind=record['kind'], receipt=str(directory / 'result.json'))


def verify_actions(plan_path, evidence_directory, *, root=ROOT):
    from rust_release_actions import verify_action_evidence
    plan, plan_path = load_plan(plan_path, root)
    if not plan['actions']:
        raise ReleaseError('This plan has no action publication scope.')
    evidence = available(Path(evidence_directory))
    directory = check_directory(plan_path, 'actions')
    results, inputs = [], []
    for action in plan['actions']:
        try:
            item = available(evidence / action['key'].rsplit('/', 1)[-1])
            paths = [item / name for name in ('preview.json', 'owner.json')]
            for name in ('before-owner.json', 'changelog.txt'):
                if (item / name).exists():
                    paths.append(item / name)
            if (evidence / 'changelog.txt').exists():
                paths.append(evidence / 'changelog.txt')
            before_inputs = input_stamp(paths)
            result = verify_action_evidence(action, plan['version'], evidence)
            if input_stamp(paths) != before_inputs:
                raise ReleaseError('Frozen action evidence changed while the check was running.')
            inputs.extend(before_inputs)
            results.append(dict(key=action['key'], status='verified', result=result))
        except (ValueError, OSError, KeyError) as error:
            results.append(dict(key=action['key'], status='failed', error=str(error)))
    passed = all(item['status'] == 'verified' for item in results)
    record = dict(schemaVersion=1, planId=plan['planId'], status='verified' if passed else 'failed',
                  kind='actions', inputs=inputs, results=results)
    write_json(directory / 'result.json', record)
    return dict(status=record['status'], kind='actions',
                receipt=str(directory / 'result.json'),
                actions=[dict(key=item['key'], status=item['status']) for item in results])


V2_WRITES = ('v2-apply', 'v2-publish')


def check_receipt(plan, attempt):
    kind = attempt.parent.name
    path = available(attempt / 'result.json')
    if not path.exists():
        # Older versions left an empty attempt on a lost response. It must
        # supersede any previous interrupted receipt, too.
        if kind in V2_WRITES:
            return dict(kind=kind, planId=plan['planId'], status='unconfirmed')
        return None
    record = read_json(path)
    if (not isinstance(record, dict) or record.get('planId') != plan['planId']
            or record.get('kind') != kind):
        raise ReleaseError('Check receipt belongs to a different frozen plan or operation.')
    if kind in V2_WRITES:
        rows = record.get('published')
        expected = [a.get('v2SharedActionId', a['sharedActionId']).lower() for a in plan['actions']]
        state = record.get('status')
        states = ('unconfirmed', 'interrupted', 'published') if kind == 'v2-publish' else ('unconfirmed', 'saved', 'unchanged')
        if (type(record.get('schemaVersion')) is not int or record['schemaVersion'] not in (1, 2) or state not in states
                or not isinstance(rows, list) or len(rows) > len(expected) or (kind == 'v2-apply' and rows)
                or (state == 'published' and len(rows) != len(expected))
                or any(not isinstance(row, dict) or set(row) != {'id', 'revision'}
                       or row['id'] != share or not v2_revision(row['revision'], 1)
                       for row, share in zip(rows, expected))):
            raise ReleaseError('Invalid V2 receipt status, target order or revision. Check remote revisions.')
        if record['schemaVersion'] == 2:
            if state != 'unconfirmed' or rows or 'revisions' in record or 'dependencies' in record:
                check_v2_scope(plan['actions'], record.get('revisions'), record.get('dependencies'))
            if state == 'interrupted' and kind == 'v2-publish':
                recovery_targets(plan['actions'], record)
    return record


def status(plan_path, *, root=ROOT):
    plan, plan_path = load_plan(plan_path, root)
    checks = {}
    published_v2 = False
    # Only this plan's explicit check directory; never scan account/config folders.
    base = plan_path.parent / 'checks'
    if base.exists():
        available(base)
        for kind in sorted(base.iterdir()):
            available(kind)
            if not kind.is_dir():
                continue
            for attempt in sorted(kind.iterdir()):
                available(attempt)
                if not attempt.is_dir():
                    continue
                path = attempt / 'result.json'
                record = check_receipt(plan, attempt)
                if record is None:
                    continue
                state = record.get('status', 'failed')
                if record['kind'] == 'v2-publish' and (state == 'published' or record.get('published')):
                    published_v2 = True
                if state == 'verified':
                    try:
                        if input_stamp([i['path'] for i in record['inputs']]) != record['inputs']:
                            state = 'stale'
                    except (OSError, ValueError):
                        state = 'stale'
                previous = checks.get(record['kind'], {})
                checks[record['kind']] = dict(kind=record['kind'], status=state, receipt=str(path),
                                             attempts=previous.get('attempts', 0) + 1)
    publish, apply = checks.get('v2-publish'), checks.get('v2-apply')
    if (publish and apply and publish['status'] == 'interrupted'
            and Path(apply['receipt']).parent.name >= Path(publish['receipt']).parent.name):
        publish['status'] = 'superseded'
    current_tag_commit = git(Path(root), 'rev-parse', '--verify', 'refs/tags/' + plan['tag'] + '^{commit}', optional=True)
    return dict(status='incomplete', planId=plan['planId'], scope=plan['scope'],
                version=plan['version'], sourceCommit=plan['sourceCommit'],
                sourceTagMatchedAtPlan=plan['sourceTagMatchedAtPlan'], sourceTagCommit=current_tag_commit,
                sourceTagMatches=current_tag_commit == plan['sourceCommit'],
                actions=[a['key'] for a in plan['actions']], checks=list(checks.values()),
                externalStages=[dict(stage=item, status='not-automated') for item in plan['externalStages']],
                toolPerformedPublication=published_v2)


class V2UpdateError(ReleaseError):
    def __init__(self, message, progress):
        super().__init__(message)
        self.progress = progress


def post_v2_update(payload):
    token = os.environ.get('QUICKER_ACCOUNT_TOKEN', '')
    server = os.environ.get('QUICKER_NEXT_SERVER', 'http://127.0.0.1:5088')
    match = re.fullmatch(r'http://127\.0\.0\.1:([0-9]{1,5})', server)
    if not match or not 0 < int(match[1]) < 65536:
        raise ReleaseError('Use the loopback Quicker Next server http://127.0.0.1:port.')
    if not token.isascii() or not re.fullmatch(r'[^\s,]+', token):
        raise ReleaseError('Set QUICKER_ACCOUNT_TOKEN to the account access token.')
    # Direct loopback connection, without proxies, cookies or redirects.
    connection = http.client.HTTPConnection('127.0.0.1', int(match[1]), timeout=120)
    try:
        connection.request('POST', '/api/v1/actions/update', json.dumps(payload).encode('utf-8'),
                           {'Content-Type': 'application/json', 'Authorization': 'Bearer ' + token})
        response = connection.getresponse()
        result = json.loads(response.read())
        if response.status != 200:
            message = f"V2 update HTTP {response.status}: {result.get('error')}".replace(token, '[redacted]')
            raise V2UpdateError(message, result.get('progress') or {})
        return result
    except (http.client.HTTPException, json.JSONDecodeError, OSError) as error:
        raise ReleaseError('V2 result unconfirmed. Check account and share revisions before retrying.') from error
    finally:
        connection.close()


def latest_v2_attempt(plan, path):
    attempts = []
    for kind in V2_WRITES:
        base = available(path.parent / 'checks' / kind)
        if base.exists():
            attempts.extend(p for p in base.iterdir() if available(p).is_dir())
    if not attempts:
        return None
    latest = max(attempts, key=lambda p: p.name)
    return latest / 'result.json', check_receipt(plan, latest)


def save_v2_receipt(path, record):
    # Never expose partial JSON. A crash before replacement leaves the
    # unconfirmed marker (or an empty, equally blocking attempt directory).
    temporary = available(path.with_name('result.tmp'))
    with temporary.open('x', encoding='utf-8', newline='\n') as stream:
        json.dump(record, stream, ensure_ascii=False, indent=2)
        stream.write('\n')
        stream.flush()
        os.fsync(stream.fileno())
    os.replace(temporary, path)


def claim_v2_attempt(plan, path, mode, prior, previous):
    # Serialize only the compare-and-record step. The OS releases this
    # per-plan lock on close, including when the process dies.
    with available(path.parent / 'v2-submit.lock').open('a+b') as lock:
        try:
            if os.name == 'nt':
                import msvcrt
                lock.seek(0)
                msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError as error:
            raise ReleaseError('Another V2 submission is in progress.') from error
        if latest_v2_attempt(plan, path) != prior:
            raise ReleaseError('V2 progress changed since preview. Check the latest attempt.')
        kind = 'v2-' + mode
        directory = check_directory(path, kind)
        if prior and directory.name <= prior[0].parent.name:
            raise ReleaseError('Cannot order V2 attempts. Check the system clock before submitting.')
        receipt = directory / 'result.json'
        pending = dict(schemaVersion=2, planId=plan['planId'], kind=kind, status='unconfirmed', published=previous)
        if prior and prior[1].get('status') == 'interrupted':
            pending.update(revisions=prior[1]['revisions'], dependencies=prior[1]['dependencies'])
        save_v2_receipt(receipt, pending)
    return receipt


def v2_revision(value, minimum=0):
    return type(value) is int and minimum <= value <= 2**53 - 1


def v2_action_key(action):
    return '1:' + action.get('v2ActionId', action['actionId']).lower()


def check_v2_scope(actions, revisions, dependencies):
    """Each action owns a set of references. A shared program has just one account revision."""
    roots = {v2_action_key(action) for action in actions}
    if (not isinstance(revisions, dict) or len(revisions) > 100
            or not isinstance(dependencies, dict) or set(dependencies) != roots):
        raise ReleaseError('Missing V2 action or dependency revisions.')
    expected = roots.copy()
    for refs in dependencies.values():
        if (not isinstance(refs, list) or len(refs) > 100
                or any(not isinstance(key, str) or not re.fullmatch(r'2:[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}', key)
                       or not uuid.UUID(key[2:]).int for key in refs)
                or refs != sorted(set(refs))):
            raise ReleaseError('Invalid V2 dependency identities.')
        expected.update(refs)
    if set(revisions) != expected or not all(v2_revision(n) for n in revisions.values()):
        raise ReleaseError('Invalid or incomplete V2 account revisions.')


def preview_scope(actions, result, frozen):
    items = result.get('items')
    if not isinstance(items, list) or len(items) > 100:
        raise ReleaseError('V2 preview did not return the account items.')
    revisions, dependencies, changed = {}, {}, set()
    for item in items:
        if (not isinstance(item, dict) or not isinstance(item.get('key'), str) or item['key'] in revisions
                or not v2_revision(item.get('revision')) or not isinstance(item.get('changes'), list)):
            raise ReleaseError('Invalid V2 preview item.')
        revisions[item['key']] = item['revision']
        if item['changes']:
            changed.add(item['key'])
    for action, row in zip(actions, result['actions']):
        key = v2_action_key(action)
        refs = row.get('dependencies')
        if (not isinstance(refs, list) or len(refs) > 100
                or ('expectedRevision' in action and action['expectedRevision'] != revisions.get(key))):
            raise ReleaseError('V2 action revision or references changed.')
        dependencies[key] = []
        for ref in refs:
            if (not isinstance(ref, dict) or not isinstance(ref.get('id'), str)
                    or not v2_revision(ref.get('revision')) or revisions.get('2:' + ref['id']) != ref['revision']):
                raise ReleaseError('V2 dependency does not match its account item.')
            dependencies[key].append('2:' + ref['id'])
        dependencies[key].sort()
    check_v2_scope(actions, revisions, dependencies)
    if frozen and (changed or any(frozen['revisions'].get(k) != n for k, n in revisions.items())
                   or any(frozen['dependencies'].get(k) != refs for k, refs in dependencies.items())):
        raise ReleaseError('V2 action or referenced subprogram changed since the last confirmed account revision.')
    return revisions, dependencies, changed


def saved_scope(progress, preview, frozen):
    before, dependencies, changed = preview
    saved = progress.get('revisions')
    if (not isinstance(saved, dict) or set(saved) != set(before)
            or progress.get('account') != ('saved' if changed else 'unchanged')
            or any(not v2_revision(saved[k]) or (saved[k] <= n if k in changed else saved[k] != n)
                   for k, n in before.items())):
        raise ReleaseError('V2 saved revisions do not match the preview. Check remote revisions.')
    # A resume checks both partitions but submits only the unchanged suffix.
    # Never substitute that smaller map for the originally saved batch.
    if frozen:
        return dict(revisions=frozen['revisions'], dependencies=frozen['dependencies'])
    return dict(revisions=saved, dependencies=dependencies)


def recovery_targets(actions, record):
    """Only replay a verified suffix of this plan, without accepting edits from the receipt."""
    done = record.get('published')
    recovery = record.get('recovery')
    remaining = recovery.get('actions') if isinstance(recovery, dict) else None
    if (not isinstance(done, list) or not isinstance(remaining, list)
            or not remaining or len(done) + len(remaining) != len(actions)):
        raise ReleaseError('Incomplete V2 recovery receipt.')
    keys = ('expectedRevision', 'expectedShareRevision', 'expectedMetadataVersion')
    for original, target in zip(actions[len(done):], remaining):
        if (not isinstance(target, dict) or set(target) != {'actionId', 'sharedActionId', 'expectedArtifactHash', *keys}
                or target['actionId'] != original.get('v2ActionId', original['actionId']).lower()
                or target['sharedActionId'] != original.get('v2SharedActionId', original['sharedActionId']).lower()
                or any(not v2_revision(target[k]) for k in keys) or not target['expectedShareRevision']
                or target['expectedRevision'] != record['revisions'][v2_action_key(original)]
                or not isinstance(target['expectedArtifactHash'], str)
                or not re.fullmatch(r'[a-f0-9]{64}', target['expectedArtifactHash'])):
            raise ReleaseError('Unexpected V2 recovery identity, version or content.')
    if 'pendingShare' in record and record['pendingShare'] != remaining[0]['sharedActionId']:
        raise ReleaseError('Pending share is not the first remaining action.')
    return remaining


def verified_publications(actions, published, before):
    if not isinstance(published, list) or len(published) != len(actions):
        raise ReleaseError('Unexpected V2 publication count. Check remote revisions.')
    receipts = []
    for action, row, preview in zip(actions, published, before):
        if (not isinstance(row, dict) or row.get('id') != action['sharedActionId'].lower()
                or not v2_revision(row.get('revision'), 1) or row['revision'] <= preview['shareRevision']):
            raise ReleaseError('V2 share identity or revision did not advance. Check remote revisions.')
        receipts.append(dict(id=row['id'], revision=row['revision']))
    return receipts


def validate_v2_response(payload, result):
    mode = payload['mode']
    actions = payload['actions']
    rows = result.get('actions') if isinstance(result, dict) else None
    if (not isinstance(rows, list) or len(rows) != len(actions) or result.get('mode') != mode
            or not isinstance(result.get('plan'), str) or not re.fullmatch(r'[a-f0-9]{64}', result['plan'])
            or ('expectedPlan' in payload and result['plan'] != payload['expectedPlan'])
            or result.get('account') not in (('untouched',) if mode == 'preview' else ('saved', 'unchanged'))
            or (mode != 'publish' and result.get('published') != [])):
        raise ReleaseError('V2 response does not match the preview plan. Check remote revisions.')
    for action, row in zip(actions, rows):
        if (not isinstance(row, dict) or any(row.get(k) != action[k].lower() for k in ('actionId', 'sharedActionId'))
                or not v2_revision(row.get('shareRevision'), 1)
                or not v2_revision(row.get('metadataVersion'))
                or ('expectedShareRevision' in action and row['shareRevision'] != action['expectedShareRevision'])
                or ('expectedMetadataVersion' in action and row['metadataVersion'] != action['expectedMetadataVersion'])
                or ('expectedArtifactHash' in action and row.get('artifactHash') != action['expectedArtifactHash'])):
            raise ReleaseError('V2 response does not match the frozen action identities or revisions.')


def update_actions_v2(plan_path, mode='preview', expected_plan=None, *, root=ROOT, resume_from=None):
    plan, path = load_plan(plan_path, root)
    if mode not in ('preview', 'apply', 'publish') or not plan['actions'] or plan['scope'] != 'actions':
        raise ReleaseError('V2 action updates require an explicit actions plan and a valid mode.')
    if expected_plan is not None and (not isinstance(expected_plan, str) or not re.fullmatch(r'[a-f0-9]{64}', expected_plan)):
        raise ReleaseError('ExpectedPlan must be the SHA-256 digest from a successful V2 preview.')
    if (mode != 'preview' and git(Path(root), 'rev-parse', '--verify', 'refs/tags/' + plan['tag'] + '^{commit}',
                                  optional=True) != plan['sourceCommit']):
        raise ReleaseError('The release tag does not match the frozen source commit.')
    notes = available(path.parent / plan['notes']['file']).read_bytes()
    if digest_bytes(notes) != plan['notes']['sha256']:
        raise ReleaseError('Frozen public notes changed.')
    actions = []
    for action in plan['actions']:
        if action['key'] not in RUST_ACTIONS or RUST_ACTIONS[action['key']] != action['command']:
            raise ReleaseError('Unexpected Rust action entry point.')
        actions.append(dict(actionId=action.get('v2ActionId', action['actionId']),
                            sharedActionId=action.get('v2SharedActionId', action['sharedActionId']),
                            clipHost=dict(command=action['command'], version=plan['hostVersion'],
                                          minimumLauncherVersion=action['minimumLauncherVersion'],
                                          updateGlobals=True, upgradeOnly=True)))
    all_actions = actions
    previous = []
    frozen = None
    change_log = notes.decode('utf-8-sig').strip()
    latest = latest_v2_attempt(plan, path) if mode != 'preview' or resume_from is not None else None
    if resume_from is not None:
        file = available(Path(resume_from))
        if (mode == 'apply' or not latest or latest[0] != file or latest[1].get('status') != 'interrupted'
                or file.parent.parent != path.parent / 'checks/v2-publish'):
            raise ReleaseError('Resume requires the latest interrupted V2 publish receipt from this plan.')
        frozen = latest[1]
        if frozen['schemaVersion'] != 2:
            raise ReleaseError('Legacy V2 receipt lacks the original account revisions. Review the remote state and '
                               'create a new plan for only the unfinished actions.')
        if mode == 'publish' and 'pendingShare' in frozen and expected_plan is None:
            raise ReleaseError('The previous share submission is unconfirmed. Check the remote share, preview with '
                               '-ResumeFrom and provide the reviewed -ExpectedPlan before publishing.')
        actions = recovery_targets(all_actions, frozen)
        previous = frozen['published']
        if previous:
            # A suffix preview alone would miss a deleted or replaced earlier share.
            check = dict(mode='preview', changeLog=change_log, actions=[
                dict(actionId=a['actionId'], sharedActionId=a['sharedActionId'], expectedShareRevision=r['revision'],
                     expectedRevision=frozen['revisions'][v2_action_key(a)])
                for a, r in zip(all_actions, previous)])
            prefix = post_v2_update(check)
            validate_v2_response(check, prefix)
            preview_scope(check['actions'], prefix, frozen)
    elif latest and (latest[1].get('kind') != 'v2-apply' or latest[1].get('status') not in ('saved', 'unchanged')):
        raise ReleaseError('V2 submission already attempted. Check the latest receipt and remote revisions before retrying.')
    elif latest and mode == 'publish':
        # After a confirmed apply, publishing must not silently write the account a second time.
        frozen = latest[1]
        if frozen['schemaVersion'] != 2:
            raise ReleaseError('Legacy V2 apply receipt lacks dependency evidence. Check remote revisions and '
                               'create a new reviewed plan before publishing.')

    payload = dict(mode='preview', changeLog=change_log, actions=actions)
    if expected_plan is not None:
        payload['expectedPlan'] = expected_plan
    preview = post_v2_update(payload)
    validate_v2_response(payload, preview)
    scope = preview_scope(actions, preview, frozen)
    if mode == 'preview':
        if previous:
            preview['previouslyPublished'] = previous
        return dict(status='ok', planId=plan['planId'], **preview)

    payload = dict(payload, mode=mode, expectedPlan=preview['plan'])
    if git(Path(root), 'rev-parse', '--verify', 'refs/tags/' + plan['tag'] + '^{commit}', optional=True) != plan['sourceCommit']:
        raise ReleaseError('Release tag changed during preview. Do not submit the stale plan.')
    receipt = claim_v2_attempt(plan, path, mode, latest, previous)
    try:
        result = post_v2_update(payload)
    except V2UpdateError as error:
        progress = error.progress
        if (mode != 'publish' or not isinstance(progress, dict)
                or not isinstance(progress.get('recovery'), dict) or progress['recovery'].get('mode') != 'preview'
                or not isinstance(progress.get('revisions'), dict)
                or progress.get('account') not in ('saved', 'unchanged')
                or not isinstance(progress.get('published'), list)):
            raise ReleaseError(f'{error} V2 result unconfirmed. Check account and share revisions.') from error
        done = len(progress['published'])
        completed = previous + verified_publications(actions[:done], progress['published'], preview['actions'])
        interrupted = dict(schemaVersion=2, planId=plan['planId'], kind='v2-publish', status='interrupted',
                           published=completed, recovery=dict(actions=progress['recovery'].get('actions')),
                           **saved_scope(progress, scope, frozen))
        if 'pendingShare' in progress:
            interrupted['pendingShare'] = progress['pendingShare']
        remaining = recovery_targets(all_actions, interrupted)
        for target, before in zip(remaining, preview['actions'][done:]):
            if (target['expectedShareRevision'] != before['shareRevision']
                    or target['expectedMetadataVersion'] != before['metadataVersion']
                    or (frozen and target['expectedArtifactHash'] != before.get('artifactHash'))):
                raise ReleaseError('V2 recovery does not match the preview and saved revisions.') from error
        save_v2_receipt(receipt, interrupted)
        raise ReleaseError(f'{error} Check remote revisions. Resume with -ResumeFrom "{receipt}".') from error
    validate_v2_response(payload, result)
    if preview_scope(actions, result, frozen) != scope:
        raise ReleaseError('V2 result references different account items. Check remote revisions.')
    saved = saved_scope(result, scope, frozen)
    confirmed = verified_publications(actions, result['published'], preview['actions']) if mode == 'publish' else []
    try:
        save_v2_receipt(receipt, dict(schemaVersion=2, planId=plan['planId'], kind='v2-' + mode,
                                     status='published' if mode == 'publish' else result['account'],
                                     published=previous + confirmed, **saved))
    except OSError as error:
        raise ReleaseError('V2 update succeeded but the receipt could not be saved. Check remote revisions.') from error
    result['receipt'] = str(receipt)
    result['revisions'] = saved['revisions']
    if previous:
        result['previouslyPublished'] = previous
    return dict(status='ok', planId=plan['planId'], **result)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='command', required=True)
    plan = commands.add_parser('plan', help='Freeze a reviewed Git source, notes and Rust action scope.')
    plan.add_argument('--scope', choices=tuple(EXTERNAL), default='full')
    plan.add_argument('--source-ref', default='HEAD')
    plan.add_argument('--version')
    plan.add_argument('--notes-file')
    plan.add_argument('--output-directory')
    plan.add_argument('--action', action='append')
    for name in ('status', 'verify-assets', 'verify-actions', 'update-actions-v2'):
        command = commands.add_parser(name)
        command.add_argument('--plan', required=True)
        if name == 'verify-assets':
            command.add_argument('--asset-directory', required=True)
            command.add_argument('--remote', action='store_true')
        if name == 'verify-actions':
            command.add_argument('--evidence-directory', required=True)
        if name == 'update-actions-v2':
            command.add_argument('--action-mode', choices=('preview', 'apply', 'publish'), default='preview')
            command.add_argument('--expected-plan')
            command.add_argument('--resume-from')
    args = parser.parse_args(argv)
    try:
        if args.command == 'plan':
            value, path = make_plan(scope=args.scope, source_ref=args.source_ref, version=args.version,
                                    notes_file=args.notes_file, output_directory=args.output_directory,
                                    action_keys=args.action)
            result = dict(status='planned', planPath=str(path), planId=value['planId'],
                          version=value['version'], sourceCommit=value['sourceCommit'], scope=value['scope'],
                          sourceTagMatchedAtPlan=value['sourceTagMatchedAtPlan'], actions=[a['key'] for a in value['actions']])
        elif args.command == 'status':
            result = status(args.plan)
        elif args.command == 'update-actions-v2':
            result = update_actions_v2(args.plan, args.action_mode, args.expected_plan, resume_from=args.resume_from)
        elif args.command == 'verify-assets':
            result = verify_assets(args.plan, args.asset_directory, remote=args.remote)
        else:
            result = verify_actions(args.plan, args.evidence_directory)
        print(json.dumps(result, ensure_ascii=False, separators=(',', ':')))
        return 1 if result['status'] == 'failed' else 0
    except (ValueError, OSError, KeyError, TypeError) as error:
        print(json.dumps(dict(status='failed', error=str(error)), ensure_ascii=False, separators=(',', ':')))
        return 1


if __name__ == '__main__':
    raise SystemExit(main())
