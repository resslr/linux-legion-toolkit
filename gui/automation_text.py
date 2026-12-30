import csv
import io
import re
import shlex

COMMAND = "command"
MACRO = re.compile(r"play-([0-9])")


def lower_start(text):
    return text if text[1:2].isupper() else text[:1].lower() + text[1:]


def csv_text(item):
    written = io.StringIO()
    csv.writer(written, lineterminator="").writerow([item])
    return written.getvalue()


def list_text(field, items):
    if field == COMMAND:
        return shlex.join(items)
    return ", ".join(csv_text(item) for item in items)


def list_items(field, text):
    if field == COMMAND:
        return shlex.split(text)
    rows = list(csv.reader([text], skipinitialspace=True))
    return [item.strip() for item in (rows[0] if rows else []) if item.strip()]


def fields_of(entry):
    return {field["id"]: field for field in entry.get("fields", [])}


def show_value(field, value):
    kind = field.get("input")
    if kind == "choice":
        names = {choice["value"]: choice["label"] for choice in field["choices"]}
        macro = MACRO.fullmatch(str(value))
        gone = f"Macro {macro[1]} (deleted)" if macro else str(value)
        return names.get(value, gone)
    if kind == "number":
        unit = field["unit"]
        return f"{value}{unit}" if unit in ("", "%") else f"{value} {unit}"
    if kind == "days":
        names = {choice["value"]: choice["label"] for choice in field["choices"]}
        if len(value) in (0, len(names)):
            return ""
        return "(" + ", ".join(names[day][:3] for day in names if day in value) + ")"
    if kind == "duration":
        return f"{value} s" if value % 60 else f"{value // 60} min"
    if kind == "devices":
        return ", ".join(device.partition(" ")[2] or f"Unnamed device ({device})" for device in value)
    if isinstance(value, list):
        return list_text(field.get("id"), [str(part) for part in value])
    return str(value)


def describe(entries, item):
    entry = entries.get(item["type"])
    if entry is None:
        return item["type"]
    known = fields_of(entry)
    if "from" in item and "to" in item:
        values = [f"{item['from']}–{item['to']}"]
        rest = [name for name in known if name not in ("from", "to")]
    else:
        values, rest = [], list(known)
    values += [show_value(known[name], item[name]) for name in rest if name in item]
    shown = " ".join(value for value in values if value)
    return f"{entry['label']}: {shown}" if shown else entry["label"]
