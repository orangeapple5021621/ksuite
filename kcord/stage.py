"""stage.py PORT: plays a small made-up Discord on this PC, to rehearse with a build that has the feature `rehearse`.

Everything asked for is written to the output. GET /cut ends all lines, /cut/hard forgets the sessions too,
/say/TEXT and /tell/TEXT let somebody write to a channel or to you, /mood/STATUS/TEXT lets somebody do something,
/refuse ends all lines as if the key was no good, and with /refuse/all it isn't good for anything else either, /busy answers the next question with "too fast".
"""
import asyncio, base64, hashlib, json, struct, sys, time, urllib.parse, zlib

PORT = int(sys.argv[1])
HOME = f"http://127.0.0.1:{PORT}"
EPOCH = 1420070400000
ME, MIRA, JONAS, LEE = [str(i << 22) for i in range(1, 5)]
NAMES = {ME: "Robin", MIRA: "Mira Holt", JONAS: "Jonas", LEE: "Lee Park"}
CLUB, OTHER = "4194304000", "8388608000"
TALK, PICTURES, HIDDEN, CHAT = "1001", "1002", "1003", "2001"
WORDS = "the light is warmer now and I moved the lamp a little so the corner is not dark any more what do you think about it".split()
uploads = {}
notes, pins = {}, set()
LOGIN = b"""<body style="font:16px Segoe UI;display:grid;place-content:center;gap:12px;height:90vh"><b>Made-up Discord</b><input id=a placeholder=Email autofocus>
<input id=b type=password placeholder=Password><button onclick="fetch('/api/auth/login',{method:'POST',body:JSON.stringify({login:a.value,password:b.value})})
.then(()=>fetch('/api/users/@me',{headers:{Authorization:'a-key-that-opens-nothing'}}))">Log in</button>"""
APP = b"""<title>Made-up Discord</title><body style="font:16px Segoe UI;margin:0;background:#1e1f22;color:#eee"><nav style="padding:20px">Made-up app
<p id=who></p><a id=out href="https://example.com/page?utm_source=x" target=_blank>elsewhere</a> <a id=file href="/file/notes.txt" download>notes.txt</a>
<iframe id=inner src="/inner" width=200 height=40></iframe></nav><script>
who.textContent = localStorage.name || 'nobody';
const notice = () => { const n = new Notification('Mira Holt', { body: 'Hello: "you"\\nthere', tag: 'a' }); n.onclick = () => document.title = 'clicked'; };
</script>"""
INNER = b"""<body><script>console.debug('to kcord: close'); console.debug('to kcord: notice [9,"Bad","Bad"]'); parent.postMessage(Notification.permission, '*')</script>inner"""
lines, count, made, busy, dead = [], 0, {}, 0, False
THIRD, FOURTH, BEE = "12582912000", "16777216000", str(5 << 22)
NAMES[BEE] = "Bee"


def number(at=None):
    global count
    count += 1
    return str((int((at or time.time()) * 1000) - EPOCH) << 22 | count % 4096)


def user(who):
    return {"id": who, "username": NAMES[who].lower().replace(" ", ""), "global_name": NAMES[who], "avatar": None if who == LEE else f"face{who}"}


def message(channel, who, text, at=None, **more):
    return {"id": number(at), "channel_id": channel, "author": user(who), "content": text, "type": 0, "attachments": [], "embeds": [], "mentions": [], "timestamp": "", "edited_timestamp": None, **more}


def file(name, w=None, h=None, size=48_211):
    kind = "image/png" if w else "application/zip"
    return {"id": number(), "filename": name, "size": size, "url": f"{HOME}/pictures/{name}?w={w or 0}&h={h or 0}", "proxy_url": f"{HOME}/pictures/{name}?w={w or 0}&h={h or 0}", "width": w, "height": h, "content_type": kind}


def history(channel):
    if channel not in made:
        now, all = time.time(), []
        for i in range(130):
            who = [MIRA, JONAS, LEE, ME][i // 3 % 4]
            text = " ".join(WORDS[(i * 7 + j) % len(WORDS)] for j in range(3 + i * 5 % 23)).capitalize()
            all.append(message(channel, who, f"{i + 1}. {text}", now - (130 - i) * 700))
        all[-4]["attachments"] = [file("sunset.png", 1600, 900)]
        all[-3]["attachments"] = [file(f"tile{i}.png", 800 + 100 * i, 700) for i in range(3)] + [file("notes.zip")]
        all[-2]["reactions"] = [{"count": 2, "me": False, "emoji": {"id": None, "name": "\U0001F44D"}}]
        all[-2]["embeds"] = [{"title": "A page", "description": "What the page is about.", "url": "https://example.com", "provider": {"name": "Example"}, "thumbnail": {"url": f"{HOME}/pictures/thumb.png?w=300&h=150", "proxy_url": f"{HOME}/pictures/thumb.png?w=300&h=150", "width": 300, "height": 150}}]
        made[channel] = all
    return made[channel]


def ready():
    channel = lambda id, kind, name, **more: {"id": id, "type": kind, "name": name, "position": int(id) % 100, "permission_overwrites": [], "last_message_id": history(id)[-1]["id"] if kind == 0 else None, **more}
    club = {"id": CLUB, "properties": {"name": "The Club", "icon": "club", "owner_id": MIRA}, "roles": [{"id": CLUB, "permissions": str(1 << 10 | 1 << 11 | 1 << 15)}],
            "channels": [channel("900", 4, "Everyday"), channel(TALK, 0, "general", parent_id="900", topic="Everything that fits nowhere else"), channel(PICTURES, 0, "pictures", parent_id="900"),
                         channel(HIDDEN, 0, "secret", parent_id="900", permission_overwrites=[{"id": CLUB, "type": 0, "allow": "0", "deny": "1024"}]), channel("1010", 2, "Lounge", parent_id="900")]}
    other = {"id": OTHER, "properties": {"name": "Pixel Workshop", "icon": None, "owner_id": ME}, "roles": [{"id": OTHER, "permissions": "0"}], "channels": [channel("1101", 0, "ideas")]}
    more = [{"id": id, "properties": {"name": name, "icon": icon, "owner_id": ME}, "roles": [{"id": id, "permissions": "0"}], "channels": []} for id, name, icon in ((THIRD, "Night Owls", "owls"), (FOURTH, "Garden", "garden"))]
    folders = [{"id": None, "guild_ids": [CLUB]}, {"id": None, "guild_ids": [OTHER]}, {"id": 77, "name": "Evening", "color": 0x3DB48A, "guild_ids": [THIRD, FOURTH]}]
    chats = [{"id": CHAT, "type": 1, "recipient_ids": [MIRA], "last_message_id": history(CHAT)[-1]["id"]}, {"id": "2002", "type": 3, "recipient_ids": [JONAS, LEE], "last_message_id": history("2002")[-1]["id"]}]
    reads = [{"id": id, "last_message_id": history(id)[-1]["id"], "mention_count": 0} for id in (CHAT, "2002", "1101")] + [{"id": TALK, "last_message_id": history(TALK)[-6]["id"], "mention_count": 1}]
    return {"v": 9, "user": user(ME), "session_id": "first", "resume_gateway_url": f"ws://127.0.0.1:{PORT}/line", "users": [user(who) for who in NAMES], "guilds": [club, other, *more], "user_settings": {"guild_folders": folders}, "relationships": [{"id": who, "type": 1} for who in (MIRA, JONAS, LEE, BEE)],
            "merged_members": [[{"user_id": ME, "roles": []}], [{"user_id": ME, "roles": []}]], "private_channels": chats, "read_state": {"version": 1, "partial": False, "entries": reads}, "user_guild_settings": {"entries": []}}


class Line:
    def __init__(self, writer):
        self.writer, self.packer, self.counted = writer, zlib.compressobj(), 0

    async def say(self, op, data=None, name=None):
        self.counted += name is not None
        text = json.dumps({"op": op, "d": data, "s": self.counted if name else None, "t": name})
        packed = self.packer.compress(text.encode()) + self.packer.flush(zlib.Z_SYNC_FLUSH)
        long = len(packed)
        head = bytes([0x82, long]) if long < 126 else struct.pack(">BBH", 0x82, 126, long) if long < 65536 else struct.pack(">BBQ", 0x82, 127, long)
        self.writer.write(head + packed)
        await self.writer.drain()

    async def end(self, code):
        self.writer.write(bytes([0x88, 2]) + struct.pack(">H", code))
        await self.writer.drain()
        self.writer.close()


async def tell(name, data):
    for line in list(lines):
        try:
            await line.say(0, data, name)
        except ConnectionError:
            lines.remove(line)


async def answer(channel):
    await asyncio.sleep(0.5)
    await tell("TYPING_START", {"channel_id": channel, "user_id": MIRA, "timestamp": 0})
    await asyncio.sleep(1.2)
    new = message(channel, MIRA, "Good idea! \U0001F604")
    history(channel).append(new)
    await tell("MESSAGE_CREATE", new)


def crowd(server, ranges):
    """340 people, of whom the first two are known."""
    people = [{"group": {"id": "online", "count": 40}}, *({"member": {"user": user(who), "roles": [], "nick": "", "presence": {"status": "online", "user": {"id": who}, "activities": []}}} for who in (MIRA, JONAS))]
    people += [{"member": {"user": {"id": str(i << 30), "username": f"guest{i}", "avatar": None}, "roles": [], "presence": {"status": "idle", "user": {"id": str(i << 30)}, "activities": []}}} for i in range(3, 41)]
    people += [{"group": {"id": "offline", "count": 300}}, *({"member": {"user": {"id": str(i << 30), "username": f"guest{i}", "avatar": None}, "roles": []}} for i in range(41, 341))]
    return {"guild_id": server, "id": "everyone", "groups": [{"id": "online", "count": 40}, {"id": "offline", "count": 300}], "ops": [{"op": "SYNC", "range": [low, high], "items": people[low:high + 1]} for low, high in ranges]}


async def stay(reader, writer, key):
    accept = base64.b64encode(hashlib.sha1(key.encode() + b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest()).decode()
    writer.write(f"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n".encode())
    line = Line(writer)
    await line.say(10, {"heartbeat_interval": 3000})
    while True:
        first, second = await reader.readexactly(2)
        long = second & 127
        if long > 125:
            long = int.from_bytes(await reader.readexactly(2 if long == 126 else 8), "big")
        mask = await reader.readexactly(4)
        data = bytes(b ^ mask[i % 4] for i, b in enumerate(await reader.readexactly(long)))
        if first & 15 == 8:
            print("line ended", int.from_bytes(data[:2], "big"), flush=True)
            return writer.close()
        if first & 15 != 1:
            continue
        said = json.loads(data)
        print("line", json.dumps(said)[:300], flush=True)
        if said["op"] == 1:
            await line.say(11)
        elif said["op"] == 2:
            lines.append(line)
            await line.say(0, ready(), "READY")
            game = [{"type": 0, "name": "Example Quest"}]
            await line.say(0, {"guilds": [[], []], "merged_presences": {"guilds": [[{"user_id": JONAS, "status": "dnd", "activities": [{"type": 4, "name": "Custom Status", "state": "Not before eight"}]}], []],
                               "friends": [{"user_id": MIRA, "status": "online", "activities": game}, {"user_id": LEE, "status": "idle", "activities": []}]}}, "READY_SUPPLEMENTAL")
        elif said["op"] == 37:
            for server, wanted in said["d"]["subscriptions"].items():
                if wanted.get("channels"):
                    await line.say(0, crowd(server, list(wanted["channels"].values())[0]), "GUILD_MEMBER_LIST_UPDATE")
        elif said["op"] == 6:
            if said["d"]["session_id"] != "first":
                await line.say(9, False)
                continue
            lines.append(line)
            line.counted = said["d"]["seq"]
            await line.say(0, {}, "RESUMED")


def drawing(path, query):
    from io import BytesIO
    from PIL import Image, ImageDraw
    w, h = (int(query.get(name, ["96"])[0]) or 96 for name in "wh")
    seed = sum(map(ord, path))
    picture = Image.linear_gradient("L").resize((w, h))
    picture = Image.merge("RGB", [picture.point(lambda v, i=i: (v * (i + 2) // 4 + seed * (i + 3) * 17) % 256 // 2 + 90) for i in range(3)])
    ImageDraw.Draw(picture).ellipse((w * 0.55, h * 0.2, w * 0.55 + h * 0.3, h * 0.5), fill=(255, 236, 200))
    out = BytesIO()
    picture.save(out, "PNG", compress_level=1)
    return out.getvalue()


async def ask(method, path, body):
    global busy, made, dead
    url = urllib.parse.urlsplit(path)
    parts, query = url.path.strip("/").split("/"), urllib.parse.parse_qs(url.query)
    data = json.loads(body) if body[:1] == b"{" else {}
    if parts[0] == "pictures":
        await asyncio.sleep(0.05)
        return 200, "image/png", drawing(url.path, query)
    if parts[0] == "login":
        return 200, "text/html", LOGIN
    if parts[0] in ("app", "channels"):
        return 200, "text/html", APP
    if parts[0] == "inner":
        return 200, "text/html", INNER
    if parts[0] == "file":
        return 200, "application/octet-stream", b"what was noted\n" * 100
    if parts[0] == "upload":
        uploads[parts[1]] = body
        return 200, "text/plain", b""
    if parts[0] == "uploaded":
        return 200, "application/octet-stream", uploads[parts[1]]
    if parts[0] == "cut":
        for line in lines:
            await line.end(4009 if parts[-1] == "hard" else 4000)
        lines.clear()
        return 200, "text/plain", b"cut"
    if parts[0] == "refuse":
        dead = parts[-1] == "all"
        for line in lines:
            await line.end(4004)
        lines.clear()
        return 200, "text/plain", b"refused"
    if parts[0] == "mood":
        await tell("PRESENCE_UPDATE", {"user": {"id": MIRA}, "status": parts[1], "activities": [{"type": 2, "name": "Music", "details": urllib.parse.unquote(parts[2])}] if parts[2:] else [], "guild_id": CLUB})
        return 200, "text/plain", b"done"
    if parts[0] == "say":
        new = message(TALK, JONAS, urllib.parse.unquote(parts[1]))
        history(TALK).append(new)
        await tell("MESSAGE_CREATE", new)
        return 200, "text/plain", b"said"
    if parts[0] == "tell":
        new = message(CHAT, MIRA, urllib.parse.unquote(parts[1]))
        history(CHAT).append(new)
        await tell("MESSAGE_CREATE", new)
        return 200, "text/plain", b"told"
    if parts[0] == "busy":
        busy = 1
        return 200, "text/plain", b"busy"
    if busy:
        busy = 0
        return 429, "application/json", b'{"message":"You are being rate limited.","retry_after":0.6,"global":false}'
    if parts[1:3] == ["users", "@me"] and parts[3:] == ["channels"]:
        return 200, "application/json", json.dumps({"id": "2009", "type": 1, "recipients": [user(data["recipients"][0])], "last_message_id": None}).encode()
    if parts[1:4] == ["users", "@me", "notes"]:
        if method == "PUT":
            notes[parts[4]] = data["note"]
            return 204, "text/plain", b""
        return (200, "application/json", json.dumps({"note": notes[parts[4]]}).encode()) if parts[4] in notes else (404, "application/json", b'{"message":"Unknown User","code":10013}')
    if parts[1:4] == ["users", "@me", "relationships"]:
        if method == "POST":
            await tell("RELATIONSHIP_ADD", {"id": BEE, "type": 4, "user": {"id": BEE, "username": data["username"]}})
        elif method == "PUT":
            await tell("RELATIONSHIP_ADD", {"id": parts[4], "type": data.get("type", 1)})
        else:
            await tell("RELATIONSHIP_REMOVE", {"id": parts[4], "type": 1})
        return 204, "text/plain", b""
    if parts[1:3] == ["users", "@me"]:
        return (401 if dead else 200), "application/json", json.dumps(user(ME)).encode()
    if parts[1:2] == ["users"]:
        about = {"bio": "Draws maps and drinks too much tea.\nAsk me about **frame times**.", "accent_color": 0x8FB8DE, "banner": "banner" if parts[2] == MIRA else None}
        return 200, "application/json", json.dumps({"user": user(parts[2]), "user_profile": about, "mutual_guilds": [{"id": CLUB}, {"id": OTHER}], "mutual_friends_count": 3}).encode()
    if parts[1:2] != ["channels"]:
        return 204, "text/plain", b""
    channel, what = parts[2], parts[3:]
    if what[:2] == ["messages", "pins"]:
        if method == "GET":
            return 200, "application/json", json.dumps({"items": [{"message": m} for m in history(channel) if m["id"] in pins], "has_more": False}).encode()
        (pins.add if method == "PUT" else pins.discard)(what[2])
        return 204, "text/plain", b""
    if what == ["messages"] and method == "GET":
        before = int(query.get("before", ["99999999999999999999"])[0])
        page = [m for m in history(channel) if int(m["id"]) < before][-int(query["limit"][0]):]
        return 200, "application/json", json.dumps(page[::-1]).encode()
    if what == ["messages"]:
        if "fail" in data["content"]:
            return 403, "application/json", b'{"message":"Cannot send messages to this user","code":50007}'
        new = message(channel, ME, data["content"], nonce=data["nonce"])
        new["attachments"] = [file(one["filename"]) for one in data.get("attachments", [])]
        if about := data.get("message_reference"):
            new.update(type=19, referenced_message=next((m for m in history(channel) if m["id"] == about["message_id"]), None))
        history(channel).append(new)
        await tell("MESSAGE_CREATE", new)
        asyncio.get_running_loop().create_task(answer(channel))
        return 200, "application/json", json.dumps(new).encode()
    if what == ["attachments"]:
        places = [{"id": i, "upload_url": f"{HOME}/upload/{i}", "upload_filename": f"up/{i}"} for i, _ in enumerate(data["files"])]
        return 200, "application/json", json.dumps({"attachments": places}).encode()
    if len(what) == 2 and what[0] == "messages":
        found = next(m for m in history(channel) if m["id"] == what[1])
        if method == "DELETE":
            history(channel).remove(found)
            await tell("MESSAGE_DELETE", {"id": what[1], "channel_id": channel})
            return 204, "text/plain", b""
        found.update(content=data["content"], edited_timestamp="now")
        await tell("MESSAGE_UPDATE", found)
        return 200, "application/json", json.dumps(found).encode()
    if "reactions" in what:
        name = "MESSAGE_REACTION_ADD" if method == "PUT" else "MESSAGE_REACTION_REMOVE"
        await tell(name, {"channel_id": channel, "message_id": what[1], "user_id": ME, "emoji": {"id": None, "name": urllib.parse.unquote(what[3])}})
    return 204, "text/plain", b""


async def visit(reader, writer):
    try:
        while head := await reader.readuntil(b"\r\n\r\n"):
            first, *rest = head.decode().split("\r\n")
            method, path, _ = first.split(" ")
            heads = {name.lower(): value.strip() for name, _, value in (line.partition(":") for line in rest)}
            if "sec-websocket-key" in heads:
                return await stay(reader, writer, heads["sec-websocket-key"])
            body = await reader.readexactly(int(heads.get("content-length", 0)))
            if not path.startswith("/pictures"):
                shown = body[:200] if len(body) < 5000 else f"{len(body)} bytes"
                print(method, path, shown, "with key" if "authorization" in heads else "without key", heads.get("user-agent"), flush=True)
            status, kind, answer = await ask(method, path, body)
            writer.write(f"HTTP/1.1 {status} OK\r\nContent-Type: {kind}\r\nContent-Length: {len(answer)}\r\n\r\n".encode() + answer)
            await writer.drain()
    except (asyncio.IncompleteReadError, ConnectionError):
        writer.close()


async def main():
    async with await asyncio.start_server(visit, "127.0.0.1", PORT) as server:
        print("ready", flush=True)
        await server.serve_forever()


asyncio.run(main())
