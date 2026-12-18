import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from inventory import measure


def reply(identifier="a", read=10):
    usage = dict(input_tokens=2, cache_read_input_tokens=read, cache_creation_input_tokens=5)
    return dict(type="assistant", message=dict(id=identifier, usage=usage), requestRef="r")


class InventoryTest(unittest.TestCase):
    def test_initial_shape_and_usage(self):
        rows = [
            dict(type="attachment", attachment=dict(type="skill_listing", skillCount=2, content="xyz")),
            dict(type="attachment", attachment=dict(type="deferred_tools_delta", addedNames=["a", "b"])),
            dict(type="api-request-shape", shapeHash="s", shape=dict(system=[dict(text="abc")], tools=[])),
            dict(type="api-request", id="r", shapeHash="s", querySource="repl_main_thread"),
            dict(type="api-request-shape", shapeHash="other", shape=dict(tools=[{}])),
            dict(reply(read=900), isSidechain=True),
            reply(), reply(),
            dict(type="system", subtype="compact_boundary"),
            dict(type="attachment", attachment=dict(type="skill_listing", skillCount=99)),
            reply("b", 20),
            dict(type="result", total_cost_usd=0.25),
        ]
        self.assertEqual(measure(map(json.dumps, rows)), dict(
            first_input=17, cache_read=10, cache_write=5, uncached=2, skills=2, skill_chars=3,
            deferred=2, tools=0, tools_json_chars=2, system_chars=3, responses=2, peak_input=27,
            compactions=1, last_result_usd=0.25))

    def test_multiple_startup_deltas_stop_at_first_main_request(self):
        def attachment(kind, **fields):
            return dict(type="attachment", attachment=dict(type=kind, **fields))

        tools = "deferred_tools_delta"
        blocks = "mcp_instructions_delta"
        rows = [
            attachment(tools, addedNames=["a", "b"], pendingMcpServers=["one", "two"]),
            attachment(blocks, addedBlocks=["ab", "c"]),
            dict(attachment(tools, addedNames=["ignored"]), isSidechain=True),
            dict(type="api-request", id="side", querySource="other"),
            attachment(tools, addedNames=["c"]),
            attachment(blocks, addedBlocks=["def"]),
            attachment(tools, addedNames=[]),
            attachment(tools, pendingMcpServers=[]),
            attachment(blocks, addedBlocks=[]),
            dict(type="api-request", id="r", querySource="repl_main_thread"),
            attachment(tools, addedNames=["too late"], pendingMcpServers=["late"]),
            attachment(blocks, addedBlocks=["ignored"]),
            reply(),
        ]
        run = measure(map(json.dumps, rows))
        self.assertEqual(run["deferred"], 3)
        self.assertEqual(run["mcp_instruction_chars"], 6)
        self.assertEqual(run["pending_servers"], 0)
        self.assertEqual(run["first_input"], 17)

    def test_missing_shape_and_cost(self):
        run = measure([json.dumps(reply())])
        self.assertNotIn("tools", run)
        self.assertNotIn("last_result_usd", run)

    def test_no_sensitive_output(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "private-name"
            command = [sys.executable, str(Path(__file__).with_name("inventory.py")), str(path)]
            for data, code in [(json.dumps(dict(reply(), text="private-text",
                                                attachment="private-value")), 0),
                               ('{"private-text":', 1), ('{"type":"private-text"}', 1)]:
                path.write_text(data)
                result = subprocess.run(command, capture_output=True, text=True)
                self.assertEqual(result.returncode, code)
                self.assertNotIn("private", result.stderr + result.stdout)


if __name__ == "__main__":
    unittest.main()
