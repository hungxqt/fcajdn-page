#!/usr/bin/env python3
"""Build static browser previews of the rewritten emails.

Usage:  python docs/improvements/email-rewrite/build-preview.py

Reads NN-*.md (subject + plain-text body) and html/NN-*.html, renders them with
sample data (Jinja2; Tera-compatible subset) and writes preview/*.html and
preview/index.html. Output is self-contained (no external assets).
"""
import html as htmllib
import os
import re
import subprocess
import sys

try:
    import jinja2
except ImportError:
    subprocess.check_call([sys.executable, "-m", "pip", "install", "jinja2"])
    import jinja2

HERE = os.path.dirname(os.path.abspath(__file__))
HTML_DIR = os.path.join(HERE, "html")
OUT_DIR = os.path.join(HERE, "preview")
os.makedirs(OUT_DIR, exist_ok=True)

BASE = "http://localhost:5202"
SAMPLE = {
    "name": "Nguyen Van A",
    "recipient_name": "Nguyen Van A",
    "event": {
        "title": "FCAJ Cloud Day Da Nang 2026",
        "starts_at_local": "Sat, Nov 14, 1:00 PM (GMT+07:00)",
        "ends_at_local": "Sat, Nov 14, 5:00 PM (GMT+07:00)",
        "location_label": "In person",
        "venue_name": "Grand Tourane Hotel Da Nang",
        "venue_address": "252 Vo Nguyen Giap, An Hai, Da Nang",
    },
    "event_title": "FCAJ Cloud Day Da Nang 2026",
    "approved": True,
    "link": BASE + "/verify-email?token=SAMPLE",
    "ttl_hours": 24,
    "ttl_minutes": 30,
    "contact_url": "https://www.facebook.com/groups/1829595901579920",
    "event_url": BASE + "/events/EV123",
    "ticket_url": BASE + "/me/events/EV123#ticket",
    "registration_url": BASE + "/me/events/EV123",
    "submission_url": BASE + "/me/submissions/SUB456",
    "review_queue_url": BASE + "/admin/registrations?event_id=EV123&status=pending",
    "preferences_url": BASE + "/me/notifications",
    "unsubscribe_url": BASE + "/unsubscribe?token=SAMPLE",
    "previous_starts_at_local": "Sat, Nov 7, 1:00 PM (GMT+07:00)",
    "previous_venue_name": "Danang Software Park",
    "revoke_note": "The seat was reassigned after a duplicate registration was found.",
    "topic_title": "Building serverless apps on AWS",
    "materials_closes_at_local": "Fri, Nov 6, 11:59 PM (GMT+07:00)",
    "attendee_application_canceled": True,
    "review_note": "Please focus the talk on a hands-on demo and resubmit next time.",
    "pending_count": 3,
}

# Per-mail sample link (auth mails)
LINKS = {
    "02": "/reset-password?token=SAMPLE",
    "03": "/me/email-ownership?token=SAMPLE",
    "04": "/me/email-change?token=SAMPLE",
    "05": "/me",
}

# Per-mail variants: (suffix, overrides). Missing/None keys are removed.
VARIANTS = {
    "06": [("", {})],
    "08": [("", {}), ("-noprev", {"previous_starts_at_local": None, "previous_venue_name": None})],
    "11": [("-approved", {"approved": True}), ("-rejected", {"approved": False})],
    "12": [("", {}), ("-nonote", {"revoke_note": None})],
    "14": [
        ("-approved", {"approved": True}),
        ("-approved-basic", {"approved": True, "materials_closes_at_local": None, "attendee_application_canceled": None}),
        ("-rejected", {"approved": False}),
        ("-rejected-nonote", {"approved": False, "review_note": None}),
    ],
    "16": [("", {}), ("-nonote", {"revoke_note": None})],
    "17": [("", {}), ("-single", {"pending_count": 1})],
}


def escape_html(v):
    return htmllib.escape(str(v), quote=True)


env = jinja2.Environment(autoescape=False, keep_trailing_newline=True)
env.filters["escape_html"] = escape_html


def parse_draft(path):
    txt = open(path, encoding="utf-8").read()
    sent = re.search(r"\*\*Sent:\*\*\s*(.+)", txt).group(1).strip()
    subject = re.search(r"\*\*Subject:\*\*\s*`(.+)`", txt).group(1)
    body = re.search(r"```\n(.*?)\n```", txt, re.S).group(1)
    title = txt.splitlines()[0].lstrip("# ").strip()
    return sent, subject, body, title


def ctx(over):
    d = {k: (dict(v) if isinstance(v, dict) else v) for k, v in SAMPLE.items()}
    for k, v in over.items():
        if v is None:
            d.pop(k, None)
        else:
            d[k] = v
    return d


def inline_md(s):
    s = re.sub(r"\{\{\s*([\w.]+)\s*\}\}", lambda m: m.group(1), s)
    s = re.sub(r"\{%\s*if\s+(\w+)\s*%\}", lambda m: "if " + m.group(1), s)
    s = htmllib.escape(s)
    return re.sub(r"`([^`]+)`", r"<code>\1</code>", s)


CSS = """
body{margin:0;background:#e8eaed;font-family:'Segoe UI',Roboto,Arial,sans-serif;color:#202124}
.wrap{max-width:760px;margin:0 auto;padding:16px}
.inbox{background:#fff;border:1px solid #dadce0;border-radius:8px 8px 0 0;padding:16px 20px;font-size:14px}
.inbox h2{margin:0 0 10px;font-size:20px;font-weight:600}
.inbox .row{color:#5f6368;margin:2px 0}.inbox .row b{color:#202124;display:inline-block;width:56px}
.inbox .sent{margin-top:10px;font-size:13px;color:#5f6368}
.mail{border:1px solid #dadce0;border-top:0;background:#f1f3f4}
details{background:#fff;border:1px solid #dadce0;border-top:0;border-radius:0 0 8px 8px;padding:12px 20px}
summary{cursor:pointer;font-weight:600;font-size:14px}
pre{white-space:pre-wrap;word-wrap:break-word;font:14px/1.5 Consolas,monospace;margin:12px 0 0}
.nav{font-size:13px;margin:0 0 12px}.nav a{color:#0b57d0}
code{background:#f1f3f4;padding:1px 4px;border-radius:4px}
"""


def page(subject, mail_html, text, sent, title, nav):
    return f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{htmllib.escape(title)} - preview</title><style>{CSS}</style></head>
<body><div class="wrap">
<p class="nav">{nav}</p>
<div class="inbox"><h2>{htmllib.escape(subject)}</h2>
<div class="row"><b>From</b> FCAJ Da Nang &lt;no-reply@fcaj.example&gt;</div>
<div class="row"><b>To</b> Nguyen Van A &lt;nguyen.van.a@example.com&gt;</div>
<div class="sent">When it is sent: {inline_md(sent)}</div></div>
<div class="mail">
{mail_html}
</div>
<details><summary>Plain-text version</summary><pre>{htmllib.escape(text)}</pre></details>
</div></body></html>
"""


def main():
    drafts = sorted(f for f in os.listdir(HERE) if re.match(r"\d\d-.*\.md$", f))
    rows = []
    for f in drafts:
        name = f[:-3]
        num = name[:2]
        sent, subj_t, body_t, title = parse_draft(os.path.join(HERE, f))
        html_t = open(os.path.join(HTML_DIR, name + ".html"), encoding="utf-8").read()
        for suffix, over in VARIANTS.get(num, [("", {})]):
            c = ctx(over)
            if num in LINKS:
                c["link"] = BASE + LINKS[num]
            subject = env.from_string(subj_t).render(**c)
            text = env.from_string(body_t).render(**c)
            html_r = env.from_string(html_t).render(**c)
            # the email body is embedded in the preview via srcdoc-less inline: use an iframe for isolation
            frame = ('<iframe title="Email HTML" style="width:100%;height:1150px;border:0;display:block" onload="try{this.style.height=(this.contentDocument.documentElement.scrollHeight+8)+&quot;px&quot;}catch(e){}" srcdoc="'
                     + htmllib.escape(html_r, quote=True) + '"></iframe>')
            fname = f"{name}{suffix}.html"
            nav = '<a href="index.html">&larr; All emails</a>'
            with open(os.path.join(OUT_DIR, fname), "w", encoding="utf-8", newline="\n") as fh:
                fh.write(page(subject, frame, text, sent, title, nav))
            rows.append((num, name, suffix, sent, subject, fname, html_r, text))

    # index
    trs = []
    for num, name, suffix, sent, subject, fname, _, _ in rows:
        label = suffix.lstrip("-") or "default"
        trs.append(
            f"<tr id='{fname[:-5]}'><td>{num}</td><td>{htmllib.escape(name[3:])}</td><td>{inline_md(sent)}</td>"
            f"<td>{htmllib.escape(subject)}</td><td><a href='{fname}'>{htmllib.escape(label)}</a></td></tr>"
        )
    anchors = "".join(f"<li><a href='{r[5]}'>{r[0]} {htmllib.escape(r[1][3:])}{htmllib.escape(r[2])}</a></li>" for r in rows)
    index = f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>FCAJ email rewrite - previews</title>
<style>{CSS}table{{border-collapse:collapse;width:100%;background:#fff;font-size:14px}}
th,td{{border:1px solid #dadce0;padding:8px 10px;text-align:left;vertical-align:top}}th{{background:#f1f3f4}}
.wrap{{max-width:1200px}}a{{color:#0b57d0}}</style></head><body><div class="wrap">
<h1>FCAJ Da Nang - rewritten emails ({len(rows)} previews)</h1>
<p>Sample data only. Each page shows the subject, the HTML email and the plain-text version.</p>
<table><thead><tr><th>#</th><th>Name</th><th>When it is sent</th><th>Rendered subject</th><th>Preview</th></tr></thead>
<tbody>{''.join(trs)}</tbody></table>
<h2>All previews</h2><ul>{anchors}</ul>
</div></body></html>
"""
    with open(os.path.join(OUT_DIR, "index.html"), "w", encoding="utf-8", newline="\n") as fh:
        fh.write(index)
    print(f"Wrote {len(rows)} preview pages + index.html to {OUT_DIR}")


if __name__ == "__main__":
    main()
