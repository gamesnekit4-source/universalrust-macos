import sys, asyncio, json, base64
sys.path.insert(0, sys.argv[1])
from shazamio import Shazam

async def main():
    audio = base64.b64decode(sys.stdin.buffer.read(), validate=True)
    result = await Shazam().recognize(audio)
    track = result.get("track") or {}
    match = None
    if track.get("title"):
        match = {"title":track["title"],"artist":track.get("subtitle"),"song_link":track.get("url")}
    print(json.dumps({"status":"success","result":match},ensure_ascii=True))

asyncio.run(main())
