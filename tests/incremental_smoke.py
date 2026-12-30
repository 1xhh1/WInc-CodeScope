"""Exercise file reuse, deletion, restart and opt-in save notifications."""
from pathlib import Path
import json
import tempfile
import sys
from manual_smoke import session, panel
from index_smoke import put, snapshot

with tempfile.TemporaryDirectory() as tmp:
    base = Path(tmp)
    root = base/"project"
    main = put(root,"main.c","void App(){Leaf(); ops->free(); free(0);}")
    other = put(root,"util.c","void Start(){App();}")
    dropped = put(root,"remove.c","void Gone(){}")
    state = snapshot(1,main,"App")
    cache = base / "project.codescope" / "index.json"
    with session(Path(sys.argv[1]).resolve(),base,root) as h:
        panel(h,state,"建立工程索引")
        h.rebuild()
        h.see({"Start","App","Leaf","free"})
    dropped.unlink()
    put(root,"new.c","void Leaf(){}")
    put(root,"util.c","void Changed(){App();}")
    with session(Path(sys.argv[1]).resolve(),base,root) as h:
        panel(h,state,"已读取本地索引")
        h.click("sync-index")
        h.see({"Changed","App","Leaf","free"},"复用 1")
        # Member calls keep their spelling and location when the index is reused.
        assert json.loads(cache.read_bytes())["qualified_calls"]["main.c"] == [[1,25]]
        identity = cache.stat()
        h.click("sync-index")
        h.see({"Changed","App","Leaf","free"},"复用 3")
        assert cache.stat().st_ino == identity.st_ino
        assert cache.stat().st_mtime_ns == identity.st_mtime_ns
        cache.unlink()
        h.click("sync-index")
        h.take("winc/render",lambda _: cache.exists() and "复用 3" in h.screen)
        h.click("auto-index")
        put(root,"util.c","void Updated(){App();}")
        h.send("winc/documentSaved",dict(path=str(other)))
        h.see({"Updated","App","Leaf","free"},"复用 2")
    with session(Path(sys.argv[1]).resolve(),base,root) as h:
        panel(h,state,"已读取本地索引")
        assert "Updated" in h.screen
    print("PASS incremental insert, edit, delete, save coalescing and restart")
