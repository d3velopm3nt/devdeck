import io
import json
from pathlib import Path
import sqlite3
from contextlib import closing
import subprocess
import sys
import tempfile
import unittest

from mail_connector import DAY_MS, Inbox, RequestError, Server, parse_allowlist, parse_folder_grants, serve


NOW = 1_800_000_000_000
SCRIPT = Path(__file__).with_name("mail_connector.py")


class ConnectorTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.db = Path(tmp.name) / "mail cache.sqlite"
        with closing(sqlite3.connect(self.db)) as con, con:
            con.executescript("""
                CREATE TABLE mail_accounts (id INTEGER PRIMARY KEY, address TEXT, last_sync INTEGER);
                CREATE TABLE mail_messages (id INTEGER PRIMARY KEY, account_id INTEGER,
                    mailbox TEXT, subject TEXT, from_name TEXT, from_addr TEXT,
                    ts INTEGER, unread INTEGER, preview TEXT, body_text TEXT, body_html TEXT);
            """)
            con.executemany("INSERT INTO mail_accounts VALUES (?,?,?)", [
                (1, "WORK@EXAMPLE.COM", NOW), (2, "personal@example.com", NOW),
                (3, "second@example.com", NOW - 1000)])
            con.executemany("INSERT INTO mail_messages VALUES (?,?,?,?,?,?,?,?,?,?,?)", [
                (10, 1, "INBOX", "Order %1", "Example", "sender@example.org", NOW, 1, "ship soon", "works", ""),
                (11, 1, "Sent", "Sent", "Example", "sender@example.org", NOW, 0, "exclude", "exclude", ""),
                (12, 2, "INBOX", "Personal", "Example", "sender@example.org", NOW, 1, "exclude", "exclude", ""),
                (13, 1, "INBOX", "Old", "Example", "sender@example.org", NOW - 91 * DAY_MS, 1, "exclude", "exclude", ""),
                (14, 3, "INBOX", "Other approved inbox", "Example", "sender@example.org", NOW, 1,
                 "invoice", "", "<p>Invoice &amp; receipt</p><img src='https://example.org/track'><script>hidden()</script>"),
            ])
        self.inbox = Inbox(self.db, parse_allowlist(["work=work@example.com", "second=second@example.com"]), lambda: NOW)

    def test_aliases_only_with_sync(self):
        x = self.inbox.call("list_mailboxes", {})
        self.assertEqual([a["mailbox"] for a in x["mailboxes"]], ["work", "second"])
        self.assertNotIn("@", json.dumps(x))
        self.assertTrue(x["mailboxes"][0]["last_sync_utc"])

    def test_exact_allowlist_and_time_and_folder(self):
        result = self.inbox.call("search_recent", {"mailbox": "work"})
        self.assertEqual([m["id"] for m in result["messages"]], [10])
        self.assertEqual(self.inbox.call("search_recent", {"mailbox": "work", "query": "%"})["messages"][0]["id"], 10)
        self.assertEqual(self.inbox.call("search_recent", {"mailbox": "work", "query": "_"} )["messages"], [])
        with self.assertRaises(RequestError):
            self.inbox.call("search_recent", {"mailbox": "personal"})
        for excluded in [11, 12, 13, 14]:
            with self.assertRaises(RequestError):
                self.inbox.call("read_message", {"mailbox": "work", "id": excluded})

    def test_explicit_folder_grant_is_exact_and_per_account(self):
        accounts = self.inbox.accounts
        grants = parse_folder_grants(["work=Sent"], accounts)
        inbox = Inbox(self.db, accounts, lambda: NOW, folders=grants)
        self.assertEqual(inbox.call("list_mailboxes", {})["mailboxes"][0]["approved_folders"], ["INBOX", "Sent"])
        self.assertEqual([m["id"] for m in inbox.call("search_recent", {"mailbox": "work", "folder": "Sent"})["messages"]], [11])
        self.assertEqual(inbox.call("read_message", {"mailbox": "work", "folder": "Sent", "id": 11})["body_text"], "exclude")
        with self.assertRaises(RequestError):
            inbox.call("read_message", {"mailbox": "work", "id": 11})
        for mailbox, folder in [("second", "Sent"), ("work", "sent"), ("work", "%")]:
            with self.assertRaises(RequestError):
                inbox.call("search_recent", {"mailbox": mailbox, "folder": folder})
        for item in ["work=*", "personal=Sent", "work="]:
            with self.assertRaises(RequestError):
                parse_folder_grants([item], accounts)

    def test_read_only_and_html(self):
        x = self.inbox.call("read_message", {"mailbox": "second", "id": 14})
        self.assertIn("Invoice & receipt", x["body_text"])
        self.assertNotIn("track", x["body_text"])
        self.assertNotIn("hidden()", x["body_text"])
        self.assertEqual(self.inbox.call("read_message", {"mailbox": "work", "id": 10})["message"]["unread"], True)
        con = self.inbox.connect()
        try:
            with self.assertRaises(sqlite3.OperationalError):
                con.execute("UPDATE mail_messages SET unread=0")
        finally:
            con.close()
        self.assertEqual(self.inbox.call("read_message", {"mailbox": "work", "id": 10})["message"]["unread"], True)

    def test_invalid_or_unsafe_inputs_are_rejected(self):
        for items in [[], ["a=*"], ["a=person@example.com", "b=person@example.com"]]:
            with self.assertRaises(RequestError):
                parse_allowlist(items)
        for args in [{"mailbox":"work","limit":100}, {"mailbox":"work","days":True},
                     {"mailbox":"work","query":None}, {"mailbox":"work","folder":"Sent"}]:
            with self.assertRaises(RequestError):
                self.inbox.call("search_recent", args)

    def test_stdio_negotiation_and_tool_limit(self):
        requests = [
            {"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}},
            {"jsonrpc":"2.0","method":"notifications/initialized"},
            {"jsonrpc":"2.0","id":2,"method":"tools/list"},
            {"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"search_recent","arguments":{"mailbox":"work"}}},
            {"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"send_mail","arguments":{}}},
        ]
        src = io.BytesIO(("".join(json.dumps(x)+"\n" for x in requests)).encode())
        out = io.StringIO()
        serve(Server(self.inbox), src, out)
        responses = [json.loads(x) for x in out.getvalue().splitlines()]
        self.assertEqual([x["id"] for x in responses], [1, 2, 3, 4])
        self.assertEqual(responses[0]["result"]["protocolVersion"], "2025-06-18")
        tools = responses[1]["result"]["tools"]
        self.assertEqual({t["name"] for t in tools}, {"list_mailboxes", "search_recent", "read_message"})
        self.assertTrue(all(t["annotations"]["readOnlyHint"] for t in tools))
        self.assertEqual(json.loads(responses[2]["result"]["content"][0]["text"])["messages"][0]["id"], 10)
        self.assertEqual(responses[3]["error"]["code"], -32602)

    def test_cli_and_schema_mismatch(self):
        cmd = [sys.executable, str(SCRIPT), "--db", str(self.db), "--account", "work=work@example.com"]
        out = subprocess.run(cmd+["--once", "list_mailboxes"], capture_output=True, text=True, check=True)
        self.assertTrue(json.loads(out.stdout)["mailboxes"][0]["configured"])
        with closing(sqlite3.connect(self.db)) as con, con:
            con.execute("DROP TABLE mail_accounts")
        failure = subprocess.run(cmd+["--once", "list_mailboxes"], capture_output=True, text=True)
        self.assertNotEqual(failure.returncode, 0)
        self.assertEqual(json.loads(failure.stdout)["error"], "DevDeck mail cache is unavailable or not compatible.")


if __name__ == "__main__":
    unittest.main()
