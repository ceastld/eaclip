"""Offline frozen-plan and scope contracts. No account, network or publication writes."""
import copy
from concurrent.futures import ThreadPoolExecutor
import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
from threading import Barrier
import unittest
from unittest.mock import patch
import uuid
import zipfile

SPEC = importlib.util.spec_from_file_location('rust_release', Path(__file__).with_name('rust_release.py'))
release = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(release)


class PlanTests(unittest.TestCase):
    def setUp(self):
        scratch = release.ROOT / '.tmp' / 'rust-release-tests'
        scratch.mkdir(parents=True, exist_ok=True)
        self.temp = tempfile.TemporaryDirectory(dir=scratch)
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name) / 'clip'
        (self.root / 'host').mkdir(parents=True)
        self.current_profile = release.read_json(release.ROOT / release.PROFILE)
        self.current_actions = release.RUST_ACTIONS
        self.profile = copy.deepcopy(self.current_profile)
        # Keep the historical two-action fixture to exercise partial batch recovery.
        batch = {'clip-main/clipboard-n10': 'clip toggle', 'clip-main/super-menu-n10': 'menu'}
        self.profile['defaultActions'] = [dict(key=key, command=command) for key, command in batch.items()]
        self.enterContext(patch.object(release, 'RUST_ACTIONS', batch))
        self.profile['actionRegistry'] = '../workspace/registry.yaml'
        (self.root / release.PROFILE).write_text(json.dumps(self.profile), encoding='utf-8')
        (self.root / 'host/Cargo.toml').write_text('[workspace.package]\nversion="0.31.16"\n')
        (self.root / 'host/launcher-compatibility.json').write_text(json.dumps({
            'requiredLauncherVersion': '0.31.7.0', 'arm64RequiredLauncherVersion': '0.31.14.1'}))
        notes = self.root / 'release-notes/rust-v0.31.16.md'
        notes.parent.mkdir(parents=True)
        notes.write_text('# ClipHost 0.31.16\n\n- Reviewed change.\n', encoding='utf-8')
        self.registry = self.root.parent / 'workspace/registry.yaml'
        self.registry.parent.mkdir()
        self.registry.write_text('''clip-main:
  clipboard-n10:
    title: Clipboard
    sharedActionId: df6cc8fc-1a67-4576-fcb0-08deace01986
    actionId: 32c12786-9bb8-4b0c-8d55-7e6a4c8a5d10
  super-menu-n10:
    title: Super menu
    sharedActionId: 2e6361fc-2d6c-442e-e199-08def9e1fa34
    actionId: 217847a2-2a0c-4396-9e14-61f4742ee16b
''', encoding='utf-8')
        self.run_git('init', '-q')
        self.run_git('add', '.')
        self.run_git('-c', 'user.name=Release test', '-c', 'user.email=release-test@example.invalid',
                     'commit', '-qm', 'fixture')
        self.run_git('tag', 'rust-v0.31.16')

    def run_git(self, *args):
        subprocess.run(['git', '-C', str(self.root), *args], capture_output=True, check=True)

    def plan(self, **args):
        return release.make_plan(root=self.root, **args)

    @staticmethod
    def reply(payload, *, applied=False):
        # Two actions share an updated program. Each also references a distinct
        # unchanged program that is invisible when only the other one is retried.
        shared = '4b76503a-85c4-4233-bf49-6d7dd6dd3f7b'
        changes = not applied and any('clipHost' in a for a in payload['actions'])
        actions = [dict(actionId=a['actionId'].lower(), sharedActionId=a['sharedActionId'].lower(),
                        shareRevision=a.get('expectedShareRevision', 6), metadataVersion=5,
                        artifactHash='b' * 64, dependencies=[
                            dict(id=shared, revision=11 if changes else 12),
                            dict(id=str(uuid.uuid5(uuid.NAMESPACE_OID, a['actionId'])), revision=7)])
                   for a in payload['actions']]
        items = [dict(key='1:' + a['actionId'], revision=9, changes=[]) for a in actions]
        items.extend(dict(key='2:' + a['dependencies'][1]['id'], revision=7, changes=[]) for a in actions)
        items.append(dict(key='2:' + shared, revision=11 if changes else 12, changes=['variables'] if changes else []))
        result = dict(mode=payload['mode'], actions=actions, plan='a' * 64, items=items,
                    published=[dict(id=a['sharedActionId'], revision=9) for a in actions]
                    if payload['mode'] == 'publish' else [],
                    account='untouched' if payload['mode'] == 'preview' else 'saved' if changes else 'unchanged')
        if payload['mode'] != 'preview':
            result['revisions'] = {item['key']: item['revision'] + int(bool(item['changes'])) for item in items}
        return result

    def interrupt(self, plan, path):
        first, last = plan['actions']
        completed = dict(id=first['v2SharedActionId'], revision=8)
        remaining = dict(actionId=last['v2ActionId'], sharedActionId=last['v2SharedActionId'], expectedRevision=9,
                         expectedShareRevision=6, expectedMetadataVersion=5, expectedArtifactHash='b' * 64)
        progress = dict(account='saved', published=[completed], recovery=dict(mode='preview', actions=[remaining]),
                        pendingShare=remaining['sharedActionId'])

        def submit(payload):
            if payload['mode'] == 'preview':
                return self.reply(payload)
            progress['revisions'] = self.reply(payload)['revisions']
            raise release.V2UpdateError('Conflict', progress)

        with patch.object(release, 'post_v2_update', side_effect=submit):
            with self.assertRaisesRegex(release.ReleaseError, 'ResumeFrom'):
                release.update_actions_v2(path, 'publish', root=self.root)
        state = release.status(path, root=self.root)
        self.assertTrue(state['toolPerformedPublication'])
        self.assertEqual('interrupted', state['checks'][0]['status'])
        return Path(state['checks'][0]['receipt']), completed, remaining

    def test_v2_uses_frozen_identity_version_notes_and_preview_by_default(self):
        self.registry.write_text(self.registry.read_text().replace('    title: Clipboard',
            '    title: Clipboard\n    v2ActionId: 10000000-0000-4000-a000-000000000002'))
        plan, path = self.plan(scope='actions')
        self.registry.unlink()
        with patch.object(release, 'post_v2_update', side_effect=self.reply) as post:
            preview = release.update_actions_v2(path, root=self.root)
            body = post.call_args.args[0]
            self.assertEqual('preview', body['mode'])
            self.assertIn('Reviewed change.', body['changeLog'])
            self.assertEqual([a['v2ActionId'] for a in plan['actions']], [a['actionId'] for a in body['actions']])
            self.assertNotEqual(plan['actions'][0]['actionId'], body['actions'][0]['actionId'])
            self.assertEqual(['clip toggle', 'menu'], [a['clipHost']['command'] for a in body['actions']])
            self.assertEqual('0.31.16.0', body['actions'][0]['clipHost']['version'])
            self.assertEqual('0.31.14.1', body['actions'][0]['clipHost']['minimumLauncherVersion'])
            self.assertTrue(all(a['clipHost']['upgradeOnly'] is True for a in body['actions']))
            result = release.update_actions_v2(path, 'publish', preview['plan'], root=self.root)
            self.assertEqual(preview['plan'], post.call_args.args[0]['expectedPlan'])
            self.assertEqual(2, len(result['published']))
            self.assertTrue(release.status(path, root=self.root)['toolPerformedPublication'])
            self.assertNotIn('changeLog', release.read_json(result['receipt']))
            self.run_git('tag', '-d', plan['tag'])
            with self.assertRaises(release.ReleaseError):
                release.update_actions_v2(path, 'apply', root=self.root)
            self.assertEqual(3, post.call_count)

    def test_v2_resume_only_publishes_unfinished_frozen_targets(self):
        plan, path = self.plan(scope='actions')
        receipt, completed, remaining = self.interrupt(plan, path)
        interrupted = release.read_json(receipt)
        self.assertEqual(2, interrupted['schemaVersion'])
        self.assertEqual([7, 7, 9, 9, 12], sorted(interrupted['revisions'].values()))
        with patch.object(release, 'post_v2_update', side_effect=self.reply) as post:
            with self.assertRaisesRegex(release.ReleaseError, 'ResumeFrom.*ExpectedPlan'):
                release.update_actions_v2(path, 'publish', root=self.root, resume_from=receipt)
            post.assert_not_called()
            review = release.update_actions_v2(path, root=self.root, resume_from=receipt)
            self.assertEqual(['preview', 'preview'], [c.args[0]['mode'] for c in post.call_args_list])
            self.assertEqual([completed], review['previouslyPublished'])
            post.reset_mock()
            saved = release.update_actions_v2(path, 'publish', review['plan'], root=self.root, resume_from=receipt)
            prefix, suffix, submit = [call.args[0] for call in post.call_args_list]
            self.assertEqual(['preview', 'preview', 'publish'], [p['mode'] for p in (prefix, suffix, submit)])
            self.assertEqual(8, prefix['actions'][0]['expectedShareRevision'])
            self.assertEqual(9, prefix['actions'][0]['expectedRevision'])
            self.assertEqual(completed['id'], prefix['actions'][0]['sharedActionId'])
            self.assertEqual('a' * 64, submit['expectedPlan'])
            self.assertEqual([remaining], post.call_args.args[0]['actions'])
            self.assertIn('Reviewed change.', post.call_args.args[0]['changeLog'])
            self.assertEqual([completed], saved['previouslyPublished'])
            finished = release.read_json(saved['receipt'])
            self.assertEqual(2, len(finished['published']))
            self.assertEqual(interrupted['revisions'], finished['revisions'])
            self.assertEqual(interrupted['dependencies'], finished['dependencies'])
            self.assertEqual(finished['revisions'], saved['revisions'])
            with self.assertRaisesRegex(release.ReleaseError, 'latest'):
                release.update_actions_v2(path, root=self.root, resume_from=receipt)
            self.assertEqual(3, post.call_count)

    def test_v2_frozen_preview_mismatch_and_invalid_digest_never_write(self):
        _, path = self.plan(scope='actions')
        with patch.object(release, 'post_v2_update', side_effect=self.reply) as post:
            for bad in ('', ' ', 'F' * 64, 'c' * 63):
                with self.assertRaises(release.ReleaseError):
                    release.update_actions_v2(path, 'publish', bad, root=self.root)
            post.assert_not_called()
            with self.assertRaisesRegex(release.ReleaseError, 'preview plan'):
                release.update_actions_v2(path, 'apply', 'c' * 64, root=self.root)
            post.assert_called_once()
            self.assertEqual('preview', post.call_args.args[0]['mode'])
            self.assertFalse((path.parent / 'checks').exists())

    def test_v2_resume_rechecks_prefix_suffix_and_referenced_programs_without_writes(self):
        plan, path = self.plan(scope='actions')
        receipt, _, _ = self.interrupt(plan, path)
        for partition in (0, 1):
            for drift in ('action', 'private', 'shared', 'missing', 'changes'):
                def submit(payload):
                    self.assertEqual('preview', payload['mode'])
                    result = self.reply(payload)
                    if result['actions'][0]['actionId'] == plan['actions'][partition]['v2ActionId']:
                        action, private, shared = result['items']
                        refs = result['actions'][0]['dependencies']
                        if drift == 'action':
                            action['revision'] += 1
                        elif drift == 'private':
                            private['revision'] = refs[1]['revision'] = 10
                        elif drift == 'shared':
                            shared['revision'] = refs[0]['revision'] = 13
                        elif drift == 'missing':
                            result['items'].remove(private)
                            refs.pop()
                        else:
                            action['changes'] = ['variables']
                    return result

                with self.subTest(partition=partition, drift=drift), patch.object(release, 'post_v2_update', side_effect=submit) as post:
                    with self.assertRaises(release.ReleaseError):
                        release.update_actions_v2(path, 'publish', 'a' * 64, root=self.root, resume_from=receipt)
                    self.assertEqual(partition + 1, post.call_count)
        self.assertEqual(1, release.status(path, root=self.root)['checks'][0]['attempts'])

    def test_v2_repeated_interruption_preserves_the_original_batch(self):
        plan, path = self.plan(scope='actions')
        receipt, first, remaining = self.interrupt(plan, path)
        initial = release.read_json(receipt)

        def conflict(payload):
            result = self.reply(payload)
            if payload['mode'] == 'preview':
                return result
            self.assertEqual([remaining], payload['actions'])
            raise release.V2UpdateError('Conflict', dict(account='unchanged', revisions=result['revisions'],
                published=[], recovery=dict(mode='preview', actions=[remaining])))

        with patch.object(release, 'post_v2_update', side_effect=conflict):
            with self.assertRaisesRegex(release.ReleaseError, 'ResumeFrom'):
                release.update_actions_v2(path, 'publish', 'a' * 64, root=self.root, resume_from=receipt)
        latest, retry = release.latest_v2_attempt(plan, path)
        self.assertNotEqual(latest, receipt)
        self.assertEqual([first], retry['published'])
        self.assertEqual(initial['revisions'], retry['revisions'])
        self.assertEqual(initial['dependencies'], retry['dependencies'])
        self.assertNotIn('pendingShare', retry)
        with patch.object(release, 'post_v2_update', side_effect=self.reply):
            result = release.update_actions_v2(path, 'publish', root=self.root, resume_from=latest)
        self.assertEqual(initial['revisions'], result['revisions'])

    def test_v2_old_and_incomplete_records_cannot_invent_prefix_revisions(self):
        plan, path = self.plan(scope='actions')
        receipt, _, _ = self.interrupt(plan, path)
        data = release.read_json(receipt)
        key = '1:' + plan['actions'][0]['v2ActionId']
        with patch.object(release, 'post_v2_update') as post:
            for mutation in (
                    lambda r: r.pop('revisions'),
                    lambda r: r.pop('dependencies'),
                    lambda r: r['revisions'].pop(key),
                    lambda r: r['revisions'].pop(r['dependencies'][key][0]),
                    lambda r: r['revisions'].update({key: True}),
                    lambda r: r['revisions'].update({key: 2**53}),
                    lambda r: r['recovery']['actions'][0].update(expectedRevision=10)):
                damaged = copy.deepcopy(data)
                mutation(damaged)
                receipt.write_text(json.dumps(damaged), encoding='utf-8')
                with self.assertRaises(release.ReleaseError):
                    release.status(path, root=self.root)
                with self.assertRaises(release.ReleaseError):
                    release.update_actions_v2(path, root=self.root, resume_from=receipt)
            data.pop('revisions')
            data.pop('dependencies')
            receipt.write_text(json.dumps(dict(data, status='unconfirmed')), encoding='utf-8')
            with self.assertRaises(release.ReleaseError):
                release.status(path, root=self.root)
            data['schemaVersion'] = 1
            receipt.write_text(json.dumps(data), encoding='utf-8')
            self.assertEqual('interrupted', release.status(path, root=self.root)['checks'][0]['status'])
            with self.assertRaisesRegex(release.ReleaseError, 'Legacy'):
                release.update_actions_v2(path, 'publish', root=self.root, resume_from=receipt)
            self.assertEqual(data, release.read_json(receipt))
            post.assert_not_called()

    def test_v2_second_interruption_cannot_replace_the_frozen_body(self):
        plan, path = self.plan(scope='actions')
        receipt, _, remaining = self.interrupt(plan, path)

        def conflict(payload):
            result = self.reply(payload)
            if payload['mode'] == 'preview':
                return result
            self.assertEqual([remaining], payload['actions'])
            altered = dict(remaining, expectedArtifactHash='c' * 64)
            raise release.V2UpdateError('Conflict', dict(account='unchanged', revisions=result['revisions'],
                published=[], recovery=dict(mode='preview', actions=[altered])))

        with patch.object(release, 'post_v2_update', side_effect=conflict) as post:
            with self.assertRaisesRegex(release.ReleaseError, 'recovery does not match'):
                release.update_actions_v2(path, 'publish', 'a' * 64, root=self.root, resume_from=receipt)
            self.assertEqual(['preview', 'preview', 'publish'], [c.args[0]['mode'] for c in post.call_args_list])
        _, pending = release.latest_v2_attempt(plan, path)
        self.assertEqual('unconfirmed', pending['status'])
        self.assertNotIn('recovery', pending)
        self.assertEqual([remaining], release.read_json(receipt)['recovery']['actions'])

    def test_v2_resumed_success_with_missing_item_stays_unconfirmed(self):
        plan, path = self.plan(scope='actions')
        receipt, _, _ = self.interrupt(plan, path)

        def missing(payload):
            result = self.reply(payload)
            if payload['mode'] == 'publish':
                del result['revisions'][result['items'][-1]['key']]
            return result

        with patch.object(release, 'post_v2_update', side_effect=missing):
            with self.assertRaises(release.ReleaseError):
                release.update_actions_v2(path, 'publish', 'a' * 64, root=self.root, resume_from=receipt)
        _, pending = release.latest_v2_attempt(plan, path)
        self.assertEqual('unconfirmed', pending['status'])
        self.assertEqual(release.read_json(receipt)['revisions'], pending['revisions'])

    def test_v2_pending_is_durable_before_post_and_blocks_another_writer(self):
        _, path = self.plan(scope='actions')
        writes = []

        def submit(payload):
            result = self.reply(payload, applied='apply' in writes)
            if payload['mode'] != 'preview':
                writes.append(payload['mode'])
                self.assertEqual('a' * 64, payload['expectedPlan'])
                pending = release.status(path, root=self.root)
                latest = next(c for c in pending['checks'] if c['kind'] == 'v2-' + payload['mode'])
                self.assertEqual('unconfirmed', release.read_json(latest['receipt'])['status'])
                self.assertFalse(pending['toolPerformedPublication'])
                with patch.object(release, 'post_v2_update') as blocked:
                    for other in ('apply', 'publish'):
                        with self.assertRaises(release.ReleaseError):
                            release.update_actions_v2(path, other, root=self.root)
                    blocked.assert_not_called()
            return result

        with patch.object(release, 'post_v2_update', side_effect=submit):
            release.update_actions_v2(path, 'apply', root=self.root)
            release.update_actions_v2(path, 'publish', root=self.root)
        self.assertEqual(['apply', 'publish'], writes)

    def test_v2_publish_after_apply_requires_same_batch_without_further_changes(self):
        for status in ('saved', 'unchanged'):
            plan, path = self.plan(scope='actions', output_directory=self.root / '.tmp' / status)
            with patch.object(release, 'post_v2_update',
                              side_effect=lambda p: self.reply(p, applied=status == 'unchanged')):
                applied = release.update_actions_v2(path, 'apply', root=self.root)
            self.assertEqual(status, applied['account'])

            for drift in ('action', 'dependency', 'bindings', 'changes', 'original'):
                def preview(payload):
                    self.assertEqual('preview', payload['mode'])
                    result = self.reply(payload, applied=drift != 'original')
                    first, second = result['actions']
                    if drift == 'action':
                        result['items'][0]['revision'] += 1
                    elif drift == 'dependency':
                        result['items'][-1]['revision'] = 13
                        first['dependencies'][0]['revision'] = second['dependencies'][0]['revision'] = 13
                    elif drift == 'bindings':
                        first['dependencies'], second['dependencies'] = second['dependencies'], first['dependencies']
                    elif drift == 'changes':
                        result['items'][-1]['changes'] = ['variables']
                    return result

                with self.subTest(status=status, drift=drift), patch.object(release, 'post_v2_update', side_effect=preview) as post:
                    with self.assertRaisesRegex(release.ReleaseError, 'last confirmed account revision'):
                        release.update_actions_v2(path, 'publish', root=self.root)
                    post.assert_called_once()
                    self.assertEqual(Path(applied['receipt']), release.latest_v2_attempt(plan, path)[0])

            with patch.object(release, 'post_v2_update', side_effect=lambda p: self.reply(p, applied=True)) as post:
                result = release.update_actions_v2(path, 'publish', 'a' * 64, root=self.root)
                self.assertEqual(['preview', 'publish'], [c.args[0]['mode'] for c in post.call_args_list])
            self.assertEqual('unchanged', result['account'])
            self.assertEqual(applied['revisions'], result['revisions'])
            self.assertEqual(2, len(result['published']))

    def test_v2_legacy_apply_cannot_prove_dependencies_before_publish(self):
        _, path = self.plan(scope='actions')
        with patch.object(release, 'post_v2_update', side_effect=self.reply):
            receipt = Path(release.update_actions_v2(path, 'apply', root=self.root)['receipt'])
        data = release.read_json(receipt)
        data.pop('dependencies')
        data['schemaVersion'] = 1
        receipt.write_text(json.dumps(data), encoding='utf-8')
        self.assertEqual('saved', release.status(path, root=self.root)['checks'][0]['status'])
        with patch.object(release, 'post_v2_update') as post:
            with self.assertRaisesRegex(release.ReleaseError, 'Legacy V2 apply'):
                release.update_actions_v2(path, 'publish', 'a' * 64, root=self.root)
            post.assert_not_called()

    def test_v2_concurrent_previews_can_claim_only_one_submission(self):
        _, path = self.plan(scope='actions')
        ready = Barrier(2, timeout=10)
        writes = []

        def submit(payload):
            if payload['mode'] == 'preview':
                ready.wait()
            else:
                writes.append(payload['mode'])
            return self.reply(payload)

        def attempt(mode):
            try:
                release.update_actions_v2(path, mode, root=self.root)
                return 'accepted'
            except release.ReleaseError as error:
                self.assertRegex(str(error), 'progress changed|submission is in progress')
                return 'blocked'

        with patch.object(release, 'post_v2_update', side_effect=submit), ThreadPoolExecutor(2) as workers:
            self.assertCountEqual(['accepted', 'blocked'], workers.map(attempt, ['publish', 'apply']))
        self.assertEqual(1, len(writes))

    def test_v2_unknown_result_supersedes_an_older_interruption(self):
        plan, path = self.plan(scope='actions')
        receipt, _, _ = self.interrupt(plan, path)

        def submit(payload):
            if payload['mode'] == 'preview':
                return self.reply(payload)
            raise release.ReleaseError('Connection lost')

        with patch.object(release, 'post_v2_update', side_effect=submit):
            with self.assertRaisesRegex(release.ReleaseError, 'Connection lost'):
                release.update_actions_v2(path, 'publish', 'a' * 64, root=self.root, resume_from=receipt)
        latest = release.status(path, root=self.root)['checks'][0]
        self.assertEqual(('unconfirmed', 2), (latest['status'], latest['attempts']))
        self.assertNotEqual(receipt, Path(latest['receipt']))
        release.check_directory(path, 'v2-publish')  # Old clients could leave empty directories.
        self.assertEqual('unconfirmed', release.status(path, root=self.root)['checks'][0]['status'])
        with patch.object(release, 'post_v2_update') as post:
            for mode in ('preview', 'publish'):
                with self.assertRaises(release.ReleaseError):
                    release.update_actions_v2(path, mode, root=self.root, resume_from=receipt)
            post.assert_not_called()
        _, reviewed = self.plan(scope='actions', action_keys=['clip-main/super-menu-n10'],
                                output_directory=self.root / '.tmp' / 'reviewed-retry')
        with patch.object(release, 'post_v2_update', side_effect=self.reply):
            new = release.update_actions_v2(reviewed, 'publish', root=self.root)
        self.assertEqual([plan['actions'][1]['v2SharedActionId']], [item['id'] for item in new['published']])
        self.assertTrue(receipt.is_file())

    def test_v2_unconfirmed_account_or_false_progress_is_not_recoverable(self):
        for i, failure in enumerate(('account', 'prefix', 'suffix', 'metadata', 'pending', 'missing', 'unchanged', 'extra')):
            plan, path = self.plan(scope='actions', output_directory=self.root / '.tmp' / str(i))
            first, last = plan['actions']
            row = dict(actionId=last['v2ActionId'], sharedActionId=last['v2SharedActionId'],
                       expectedRevision=9, expectedShareRevision=6, expectedMetadataVersion=5, expectedArtifactHash='b' * 64)
            progress = dict(account='saved', published=[dict(id=first['v2SharedActionId'], revision=8)],
                            recovery=dict(mode='preview', actions=[row]))
            if failure == 'account':
                progress['account'] = 'unconfirmed'
            elif failure == 'prefix':
                progress['published'][0]['revision'] = 6
            elif failure == 'suffix':
                row['expectedRevision'] = 8
            elif failure == 'metadata':
                row['expectedMetadataVersion'] = 3
            elif failure == 'pending':
                progress['pendingShare'] = first['v2SharedActionId']

            def submit(payload):
                if payload['mode'] == 'preview':
                    return self.reply(payload)
                result = self.reply(payload)
                saved = progress['revisions'] = result['revisions']
                if failure == 'missing':
                    del saved['1:' + first['v2ActionId']]
                elif failure == 'unchanged':
                    saved[result['items'][-1]['key']] = 11
                elif failure == 'extra':
                    saved['extra'] = 99
                raise release.V2UpdateError('Conflict', progress)

            with self.subTest(failure=failure), patch.object(release, 'post_v2_update', side_effect=submit):
                with self.assertRaises(release.ReleaseError):
                    release.update_actions_v2(path, 'publish', root=self.root)
                current = release.status(path, root=self.root)
                self.assertFalse(current['toolPerformedPublication'])
                self.assertEqual('unconfirmed', current['checks'][0]['status'])

    def test_v2_changed_completed_share_or_tampered_suffix_stops_before_submit(self):
        plan, path = self.plan(scope='actions')
        receipt, _, _ = self.interrupt(plan, path)

        def changed(payload):
            result = self.reply(payload)
            result['actions'][0]['shareRevision'] += 1
            return result

        with patch.object(release, 'post_v2_update', side_effect=changed) as post:
            with self.assertRaises(release.ReleaseError):
                release.update_actions_v2(path, 'publish', 'a' * 64, root=self.root, resume_from=receipt)
            post.assert_called_once()
            self.assertEqual('preview', post.call_args.args[0]['mode'])
        data = release.read_json(receipt)
        with patch.object(release, 'post_v2_update') as post:
            for mutation in (
                    lambda r: r.update(pendingShare='other'),
                    lambda r: r.update(schemaVersion=True),
                    lambda r: r['published'][0].update(revision=True),
                    lambda r: r['recovery']['actions'][0].update(defaults={'x': 'unexpected'}),
                    lambda r: r['recovery']['actions'][0].update(expectedRevision=2**53)):
                edited = copy.deepcopy(data)
                mutation(edited)
                receipt.write_text(json.dumps(edited), encoding='utf-8')
                with self.assertRaises(release.ReleaseError):
                    release.update_actions_v2(path, root=self.root, resume_from=receipt)
            post.assert_not_called()

    def test_v2_invalid_or_replayed_receipt_stays_unconfirmed(self):
        for i, bad in enumerate((True, 1.5, 0, 5, 6, 2**53, 'reversed', 'plan')):
            _, path = self.plan(scope='actions', output_directory=self.root / '.tmp' / str(i))

            def submit(payload):
                result = self.reply(payload)
                if payload['mode'] == 'publish':
                    if bad == 'reversed':
                        result['published'].reverse()
                    elif bad == 'plan':
                        result['plan'] = 'd' * 64
                    else:
                        result['published'][0]['revision'] = bad
                return result

            with self.subTest(bad=bad), patch.object(release, 'post_v2_update', side_effect=submit):
                with self.assertRaises(release.ReleaseError):
                    release.update_actions_v2(path, 'publish', root=self.root)
                state = release.status(path, root=self.root)
                self.assertFalse(state['toolPerformedPublication'])
                self.assertEqual('unconfirmed', state['checks'][0]['status'])

    def test_v2_does_not_submit_dependency_plans_or_forward_tokens_off_machine(self):
        _, path = self.plan(scope='dependencies')
        with patch.object(release, 'post_v2_update') as post:
            with self.assertRaises(release.ReleaseError):
                release.update_actions_v2(path, root=self.root)
            post.assert_not_called()
        with patch.object(release.os, 'environ', dict(QUICKER_ACCOUNT_TOKEN='fake',
                                                    QUICKER_NEXT_SERVER='https://example.invalid')):
            with self.assertRaises(release.ReleaseError):
                release.post_v2_update({})

    def test_plan_freezes_tag_notes_and_both_action_identities(self):
        plan, path = self.plan(scope='actions')
        self.assertTrue(plan['sourceTagMatchedAtPlan'])
        self.assertEqual('ceastld/eaclip', plan['profile']['sourceRepository'])
        self.assertEqual(['x64'], [a['name'] for a in plan['profile']['architectures']])
        self.assertEqual(['clip-main/clipboard-n10', 'clip-main/super-menu-n10'],
                         [a['key'] for a in plan['actions']])
        self.assertEqual('menu', plan['actions'][1]['command'])
        self.assertEqual('0.31.14.1', plan['actions'][0]['minimumLauncherVersion'])
        self.assertEqual(plan, release.load_plan(path, self.root)[0])

    def test_plan_freezes_selected_public_tag_instead_of_development_head(self):
        (self.root / 'private-development.txt').write_text('not part of the public source snapshot')
        self.run_git('add', 'private-development.txt')
        self.run_git('-c', 'user.name=Release test', '-c', 'user.email=release-test@example.invalid',
                     'commit', '-qm', 'private development after public tag')
        plan, _ = self.plan(source_ref='rust-v0.31.16')
        self.assertEqual(release.git(self.root, 'rev-parse', 'rust-v0.31.16^{commit}'), plan['sourceCommit'])
        self.assertNotEqual(release.git(self.root, 'rev-parse', 'HEAD'), plan['sourceCommit'])
        self.assertTrue(plan['sourceTagMatchedAtPlan'])

    def test_selected_old_tag_reads_historical_notes(self):
        (self.root / 'release-notes/public').mkdir()
        self.run_git('mv', 'release-notes/rust-v0.31.16.md', 'release-notes/public/rust-v0.31.16.md')
        self.run_git('-c', 'user.name=Release test', '-c', 'user.email=release-test@example.invalid',
                     'commit', '-qm', 'historical notes layout')
        self.run_git('tag', 'old-notes-layout')
        plan, path = self.plan(source_ref='old-notes-layout')
        self.assertEqual('release-notes/public/rust-v{version}.md', plan['profile']['publicNotesPattern'])
        self.assertEqual(plan, release.load_plan(path, self.root)[0])

    def test_selected_old_tag_uses_legacy_paths_and_keeps_frozen_plan_readable(self):
        self.run_git('mv', 'host', 'host-tauri')
        legacy = dict(self.profile, versionSource='host-tauri/Cargo.toml',
                      launcherCompatibilityFile='host-tauri/launcher-compatibility.json')
        (self.root / 'host-tauri/release-profile.json').write_text(json.dumps(legacy), encoding='utf-8')
        self.run_git('add', '.')
        self.run_git('-c', 'user.name=Release test', '-c', 'user.email=release-test@example.invalid',
                     'commit', '-qm', 'legacy layout')
        self.run_git('tag', 'legacy-layout')
        self.run_git('mv', 'host-tauri', 'host')
        (self.root / release.PROFILE).write_text(json.dumps(self.profile), encoding='utf-8')
        self.run_git('add', '.')
        self.run_git('-c', 'user.name=Release test', '-c', 'user.email=release-test@example.invalid',
                     'commit', '-qm', 'current layout')

        plan, path = self.plan(source_ref='legacy-layout')
        self.assertEqual('host-tauri/Cargo.toml', plan['profile']['versionSource'])
        self.assertEqual('host-tauri/launcher-compatibility.json', plan['profile']['launcherCompatibilityFile'])
        self.assertEqual(release.git(self.root, 'rev-parse', 'legacy-layout^{commit}'), plan['sourceCommit'])
        self.assertEqual('0.31.16', plan['version'])
        self.assertEqual('0.31.14.1', plan['launcherCompatibility']['arm64RequiredLauncherVersion'])
        frozen = path.read_bytes()
        # A frozen historical plan never depends on today's profile or layout.
        (self.root / release.PROFILE).write_text('{}', encoding='utf-8')
        self.assertEqual(plan, release.load_plan(path, self.root)[0])
        self.assertEqual(frozen, path.read_bytes())

    def test_selected_commit_rejects_both_workspace_layouts(self):
        legacy = self.root / 'host-tauri'
        legacy.mkdir()
        (legacy / 'Cargo.toml').write_text('[workspace.package]\nversion="0.31.16"\n')
        self.run_git('add', '.')
        self.run_git('-c', 'user.name=Release test', '-c', 'user.email=release-test@example.invalid',
                     'commit', '-qm', 'ambiguous layout')
        with self.assertRaisesRegex(release.ReleaseError, 'exactly one host or host-tauri'):
            self.plan()
        self.assertFalse((self.root / '.tmp').exists())

    def test_dirty_legacy_directory_does_not_change_selected_commit_layout(self):
        legacy = self.root / 'host-tauri'
        legacy.mkdir()
        (legacy / 'Cargo.toml').write_text('[workspace.package]\nversion="9.9.9"\n')
        plan, _ = self.plan()
        self.assertEqual('host/Cargo.toml', plan['profile']['versionSource'])
        self.assertEqual('host/launcher-compatibility.json', plan['profile']['launcherCompatibilityFile'])
        self.assertEqual('0.31.16', plan['version'])

    def test_managed_worktree_uses_primary_checkout_sibling_registry(self):
        worktree = self.root / '.tmp' / 'managed' / 'clip'
        worktree.parent.mkdir(parents=True)
        self.run_git('worktree', 'add', '--detach', str(worktree), 'HEAD')
        self.addCleanup(lambda: self.run_git('worktree', 'remove', '--force', str(worktree)))
        plan, _ = release.make_plan(root=worktree, scope='actions')
        self.assertEqual('menu', plan['actions'][1]['command'])
        self.assertEqual('217847a2-2a0c-4396-9e14-61f4742ee16b', plan['actions'][1]['actionId'])

    def test_explicit_architectures_keep_native_package_identities(self):
        arm64 = dict(name='arm64', target='aarch64-pc-windows-msvc',
                     packageName='cea.cliphost.rust.arm64')
        self.profile['architectures'].append(arm64)
        (self.root / release.PROFILE).write_text(json.dumps(self.profile), encoding='utf-8')
        plan, _ = self.plan()
        self.assertEqual(['x64', 'arm64'], [a['name'] for a in plan['profile']['architectures']])

    def test_architecture_scope_rejects_empty_duplicate_or_mismatched_packages(self):
        for architectures in ([], self.profile['architectures'] * 2,
                              [dict(name='x64', target='aarch64-pc-windows-msvc',
                                    packageName='cea.cliphost.rust')]):
            profile = copy.deepcopy(self.profile)
            profile['architectures'] = architectures
            (self.root / release.PROFILE).write_text(json.dumps(profile), encoding='utf-8')
            with self.subTest(architectures=architectures), self.assertRaises(release.ReleaseError):
                self.plan()

    def test_asset_checks_use_only_the_frozen_architectures_locally_and_remotely(self):
        import rust_release_assets as assets
        definitions = {
            'x64': dict(name='x64', target='x86_64-pc-windows-msvc', packageName='cea.cliphost.rust'),
            'arm64': dict(name='arm64', target='aarch64-pc-windows-msvc', packageName='cea.cliphost.rust.arm64'),
        }
        for selected in (('x64',), ('arm64',), ('x64', 'arm64')):
            label = '-'.join(selected)
            self.profile['architectures'] = [definitions[a] for a in selected]
            (self.root / release.PROFILE).write_text(json.dumps(self.profile), encoding='utf-8')
            _, plan_path = self.plan(output_directory=self.root / '.tmp' / ('plan-' + label))
            directory = self.root / '.tmp' / ('assets-' + label)
            directory.mkdir()
            for arch in selected:
                stem = f'eaclip-0.31.16-windows-{arch}'
                with zipfile.ZipFile(directory / (stem + '.zip'), 'w') as archive:
                    archive.writestr('ClipHost-Rust/cliphost-app.exe', b'frozen fixture bytes')
                (directory / (stem + '.build-info.json')).write_text(json.dumps(dict(
                    product='ClipHost Rust', version='0.31.16.0', architecture=arch,
                    target=definitions[arch]['target'], renderer='gpui', profile='release',
                    embeddedFrontend=False)), encoding='utf-8')
                (directory / (stem + '.SHA256SUMS.txt')).write_text(''.join(
                    hashlib.sha256((directory / name).read_bytes()).hexdigest() + '  ' + name + '\n'
                    for name in (stem + '.zip', stem + '.build-info.json')), encoding='utf-8')
            manifest = assets.validate_local_assets('0.31.16', directory, architectures=selected)
            self.assertEqual(3 * len(selected), len(manifest['files']))
            with self.assertRaisesRegex(assets.AssetValidationError, 'missing=.*setup.exe'):
                assets.validate_local_assets('0.31.16', directory, architectures=selected, require_installers=True)

            for arch in selected:
                stem = f'eaclip-0.31.16-windows-{arch}-setup'
                installer = directory / (stem + '.exe')
                installer.write_bytes(b'frozen installer fixture')
                digest = hashlib.sha256(installer.read_bytes()).hexdigest()
                (directory / (stem + '.sha256')).write_text(f'{digest}  {installer.name}\n', encoding='utf-8')
            manifest = assets.validate_local_assets('0.31.16', directory, architectures=selected, require_installers=True)
            self.assertEqual(5 * len(selected), len(manifest['files']))
            metadata = dict(tag_name=manifest['tag'], draft=False,
                html_url='https://github.com/ceastld/eaclip/releases/tag/' + manifest['tag'],
                assets=[dict(name=f['name'], state='uploaded', size=f['sizeBytes'],
                    digest='sha256:' + f['sha256'], browser_download_url=
                    'https://github.com/ceastld/eaclip/releases/download/' + manifest['tag'] + '/' + f['name'])
                    for f in manifest['files']])
            def download(asset, destination):
                destination.write_bytes((directory / asset['name']).read_bytes())
            with patch.object(assets, '_run_gh', return_value=json.dumps(metadata)), \
                    patch.object(assets, '_download_public_asset', side_effect=download):
                for remote in (False, True):
                    with self.subTest(architectures=selected, remote=remote):
                        result = release.verify_assets(plan_path, directory, remote=remote, root=self.root)
                        self.assertEqual('verified', result['status'])
                        verified = release.read_json(result['receipt'])['result']
                        self.assertEqual({f['name'] for f in manifest['files']},
                                         {f['name'] for f in verified['assets' if remote else 'files']})
            installer.write_bytes(b'changed installer fixture')
            with self.assertRaisesRegex(assets.AssetValidationError, 'Checksum mismatch: .*setup.exe'):
                assets.validate_local_assets('0.31.16', directory, architectures=selected, require_installers=True)

    def test_selected_commit_not_dirty_worktree_controls_version_and_notes(self):
        (self.root / 'host/Cargo.toml').write_text('[workspace.package]\nversion="9.9.9"\n')
        plan, _ = self.plan()
        self.assertEqual('0.31.16', plan['version'])
        with self.assertRaises(release.ReleaseError):
            self.plan(version='9.9.9')

    def test_changed_registry_does_not_retarget_existing_plan(self):
        plan, path = self.plan(scope='actions')
        self.registry.write_text('not a registry', encoding='utf-8')
        self.assertEqual(plan['actions'], release.load_plan(path, self.root)[0]['actions'])

    def test_existing_plan_is_never_overwritten(self):
        _, path = self.plan()
        original = path.read_bytes()
        with self.assertRaises(FileExistsError):
            self.plan()
        self.assertEqual(original, path.read_bytes())

    def test_tampered_plan_or_notes_refuse_resume(self):
        plan, path = self.plan(scope='actions')
        plan['actions'][0]['actionId'] = plan['actions'][1]['actionId']
        path.write_text(json.dumps(plan), encoding='utf-8')
        with self.assertRaises(release.ReleaseError):
            release.load_plan(path, self.root)
        plan, path = self.plan(output_directory=self.root / '.tmp/other')
        (path.parent / 'public-notes.md').write_text('different notes')
        with self.assertRaises(release.ReleaseError):
            release.load_plan(path, self.root)

    def test_dependency_scope_has_no_action_or_github_write_stage(self):
        plan, path = self.plan(scope='dependencies')
        self.assertEqual([], plan['actions'])
        self.assertEqual('dependencies', release.status(path, root=self.root)['scope'])
        with self.assertRaises(release.ReleaseError):
            self.plan(scope='dependencies', action_keys=['clip-main/super-menu-n10'])

    def test_scope_cannot_select_legacy_or_csharp_panel(self):
        for keys in (['clip-main/panel-n10'], ['clip-legacy/super-menu'],
                     ['clip-main/clipboard-n10'] * 2, []):
            with self.subTest(keys=keys), self.assertRaises(release.ReleaseError):
                self.plan(scope='actions', action_keys=keys)

    def test_current_profile_releases_from_git_and_only_targets_the_stable_clipboard_on_request(self):
        profile = self.current_profile
        profile['actionRegistry'] = '../workspace/registry.yaml'
        (self.root / release.PROFILE).write_text(json.dumps(profile), encoding='utf-8')
        self.registry.unlink()
        with patch.object(release, 'RUST_ACTIONS', self.current_actions):
            full, _ = self.plan()
            self.assertEqual([], full['actions'])
            self.assertIn('update-feed', full['externalStages'])
            self.assertNotIn('dependencies', full['externalStages'])
            self.assertNotIn('official-launcher-availability', full['gates'])
            with self.assertRaises(release.ReleaseError):
                self.plan(action_keys=['eaclip/clipboard'])

            self.registry.write_text('''eaclip:
  clipboard:
    title: Clipboard
    sharedActionId: 9ec53d43-5539-4571-6886-08d8c752bfcb
    actionId: ec5f9b1d-9e0a-44de-a431-56d6899b3575
''', encoding='utf-8')
            plan, _ = self.plan(scope='actions')
            self.assertEqual(['eaclip/clipboard'], [a['key'] for a in plan['actions']])
            self.assertEqual('9ec53d43-5539-4571-6886-08d8c752bfcb', plan['actions'][0]['sharedActionId'])
            with self.assertRaises(release.ReleaseError):
                self.plan(scope='actions', action_keys=['clip-main/clipboard-n10'])

    def test_invalid_or_duplicate_registry_identity_is_rejected(self):
        original = self.registry.read_text(encoding='utf-8')
        for text in (original.replace('217847a2-2a0c-4396-9e14-61f4742ee16b', 'not-a-guid'),
                     original.replace('217847a2-2a0c-4396-9e14-61f4742ee16b',
                                      '32c12786-9bb8-4b0c-8d55-7e6a4c8a5d10'),
                     original + '  super-menu-n10:\n    title: Duplicate\n'):
            self.registry.write_text(text, encoding='utf-8')
            with self.assertRaises(release.ReleaseError):
                self.plan(scope='actions')

    def test_profile_cannot_disable_safety_gate_or_change_release_repository(self):
        for key, value in (('gateSet', 'none'), ('releaseRepository', 'other/repo'),
                           ('publicNotesPattern', 'release-notes/v{version}.md'),
                           ('tagPattern', 'v{version}'),
                           ('defaultActions', [dict(key='clip-main/panel-n10', command='panel show')])):
            profile = copy.deepcopy(self.profile)
            profile[key] = value
            (self.root / release.PROFILE).write_text(json.dumps(profile), encoding='utf-8')
            with self.assertRaises(release.ReleaseError):
                self.plan()

    def test_outputs_stay_in_project_scratch(self):
        with self.assertRaises(release.ReleaseError):
            self.plan(output_directory=self.root.parent / 'elsewhere')

    def test_status_marks_changed_evidence_stale_and_never_claims_full_completion(self):
        plan, path = self.plan()
        evidence = path.parent / 'capture.json'
        evidence.write_text('{"ok":true}')
        directory = release.check_directory(path, 'actions')
        release.write_json(directory / 'result.json', dict(
            planId=plan['planId'], status='verified', kind='actions', inputs=release.input_stamp([evidence])))
        value = release.status(path, root=self.root)
        self.assertEqual('verified', value['checks'][0]['status'])
        self.assertEqual('incomplete', value['status'])
        self.assertFalse(value['toolPerformedPublication'])
        evidence.write_text('different')
        self.assertEqual('stale', release.status(path, root=self.root)['checks'][0]['status'])

    def test_foreign_receipt_is_rejected(self):
        _, path = self.plan()
        directory = release.check_directory(path, 'actions')
        release.write_json(directory / 'result.json', dict(planId='other', status='verified'))
        with self.assertRaises(release.ReleaseError):
            release.status(path, root=self.root)

    def test_status_detects_a_deleted_source_tag(self):
        _, path = self.plan()
        self.run_git('tag', '-d', 'rust-v0.31.16')
        value = release.status(path, root=self.root)
        self.assertTrue(value['sourceTagMatchedAtPlan'])
        self.assertFalse(value['sourceTagMatches'])

    def test_status_is_compact_and_preserves_failed_attempt_history(self):
        plan, path = self.plan()
        for state in ('verified', 'failed'):
            directory = release.check_directory(path, 'actions')
            release.write_json(directory / 'result.json', dict(
                planId=plan['planId'], status=state, kind='actions', inputs=[]))
        checks = release.status(path, root=self.root)['checks']
        self.assertEqual(1, len(checks))
        self.assertEqual(2, checks[0]['attempts'])
        self.assertEqual('failed', checks[0]['status'])

    def test_one_action_failure_is_a_failed_bundle(self):
        plan, path = self.plan(scope='actions')
        evidence = path.parent / 'evidence'
        item = evidence / 'clipboard-n10'
        item.mkdir(parents=True)
        (item / 'preview.json').write_text('{}')
        (item / 'owner.json').write_text('{}')
        def verifier(action, version, directory):
            if action['key'].endswith('super-menu-n10'):
                raise ValueError('wrong version')
            return {'status': 'verified'}
        with patch.dict('sys.modules', {'rust_release_actions': type('Fake', (), {
                'verify_action_evidence': staticmethod(verifier)})}):
            result = release.verify_actions(path, evidence, root=self.root)
        self.assertEqual('failed', result['status'])
        self.assertEqual(['verified', 'failed'], [a['status'] for a in result['actions']])

    def test_shared_changelog_is_part_of_stale_evidence_detection(self):
        _, path = self.plan(scope='actions', action_keys=['clip-main/super-menu-n10'])
        evidence = path.parent / 'evidence'
        item = evidence / 'super-menu-n10'
        item.mkdir(parents=True)
        for name in ('preview.json', 'owner.json'):
            (item / name).write_text('{}')
        changelog = evidence / 'changelog.txt'
        changelog.write_text('Reviewed notes')
        with patch.dict('sys.modules', {'rust_release_actions': type('Fake', (), {
                'verify_action_evidence': staticmethod(lambda *args: {'status': 'verified'})})}):
            self.assertEqual('verified', release.verify_actions(path, evidence, root=self.root)['status'])
        changelog.write_text('Changed notes')
        self.assertEqual('stale', release.status(path, root=self.root)['checks'][0]['status'])

    def test_evidence_changed_during_verification_fails_the_attempt(self):
        _, path = self.plan(scope='actions', action_keys=['clip-main/super-menu-n10'])
        evidence = path.parent / 'evidence'
        item = evidence / 'super-menu-n10'
        item.mkdir(parents=True)
        for name in ('preview.json', 'owner.json'):
            (item / name).write_text('{}')
        def verifier(*args):
            (item / 'preview.json').write_text('Changed during check')
            return {'status': 'verified'}
        with patch.dict('sys.modules', {'rust_release_actions': type('Fake', (), {
                'verify_action_evidence': staticmethod(verifier)})}):
            self.assertEqual('failed', release.verify_actions(path, evidence, root=self.root)['status'])


if __name__ == '__main__':
    unittest.main()
