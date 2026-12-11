import unittest
from unittest.mock import patch
import codegen


class BackendCoverageTests(unittest.TestCase):
    def test_rust_codegen_includes_shared_and_rust_methods(self):
        shared = {"id": "Ping", "name": "ping"}
        rust = {"id": "MobileSyncStatusGet", "name": "mobileSync.status.get", "backends": ["tauri"]}
        methods = [shared, rust]
        tauri = codegen.for_backend(methods, "tauri")
        self.assertEqual(tauri, methods)
        self.assertIn("MobileSyncStatusGet", codegen.generate_ts(methods))
        self.assertIn("MOBILE_SYNC_STATUS_GET", codegen.generate_rust(tauri))
        with patch.object(codegen, "read_rust_router_sources", return_value='"ping"'):
            self.assertEqual(codegen.validate_rust_router_coverage(tauri), ["MobileSyncStatusGet"])


if __name__ == "__main__":
    unittest.main()
