# /// script
# requires-python = ">=3.12"
# dependencies = ["modal"]
# ///
import modal

app = modal.App("lichess-evals")
image = modal.Image.debian_slim(python_version="3.12").pip_install("pyarrow", "zstandard", "huggingface_hub")

@app.function(image=image, cpu=8, memory=32768, timeout=7200, secrets=[modal.Secret.from_name("huggingface-secret-2")])
def process_evals():
    import os, subprocess
    os.environ["HF_XET_HIGH_PERFORMANCE"] = "1"
    import zstandard, urllib.request
    import pyarrow as pa, pyarrow.json as paj, pyarrow.compute as pc, pyarrow.parquet as pq
    from pathlib import Path
    from huggingface_hub import HfApi

    os.makedirs("/tmp/lichess-evals", exist_ok=True)
    out = Path("/tmp/lichess-evals-parquet")
    out.mkdir(exist_ok=True)

    print("Downloading...")
    urllib.request.urlretrieve("https://database.lichess.org/lichess_db_eval.jsonl.zst", "/tmp/evals.jsonl.zst")

    print("Decompressing...")
    with open("/tmp/evals.jsonl.zst", "rb") as f_in, open("/tmp/evals.jsonl", "wb") as f_out:
        zstandard.ZstdDecompressor().copy_stream(f_in, f_out)
    os.remove("/tmp/evals.jsonl.zst")

    print("Splitting...")
    subprocess.run(["split", "-n", "l/20", "/tmp/evals.jsonl", "/tmp/lichess-evals/part_", "--additional-suffix=.jsonl"], check=True)
    os.remove("/tmp/evals.jsonl")

    print("Processing...")
    files = sorted(Path("/tmp/lichess-evals").glob("part_*.jsonl"))
    for i, f in enumerate(files):
        table = paj.read_json(str(f))
        parent_idx = pc.list_parent_indices(table["evals"])
        fen = pc.take(table["fen"], parent_idx)
        evals_flat = pc.list_flatten(table["evals"])
        depth = pc.struct_field(evals_flat, "depth")
        knodes = pc.struct_field(evals_flat, "knodes")
        pvs = pc.struct_field(evals_flat, "pvs")
        parent_idx2 = pc.list_parent_indices(pvs)
        pvs_flat = pc.list_flatten(pvs)
        result = pa.table({
            "fen": pc.take(fen, parent_idx2),
            "line": pc.struct_field(pvs_flat, "line"),
            "depth": pc.take(depth, parent_idx2).cast(pa.uint8()),
            "knodes": pc.take(knodes, parent_idx2).cast(pa.int32()),
            "cp": pc.struct_field(pvs_flat, "cp").cast(pa.int16(), safe=False),
            "mate": pc.struct_field(pvs_flat, "mate").cast(pa.int8(), safe=False),
        })
        pq.write_table(result, out / f"data_{i:04d}.parquet")
        f.unlink()
        print(f"data_{i:04d}: {result.num_rows:,} rows")

    print("Uploading...")
    api = HfApi()
    api.upload_folder(
        repo_id="Lichess/chess-position-evaluations",
        folder_path=str(out),
        path_in_repo="data",
        repo_type="dataset",
        delete_patterns="data/*.parquet",
    )
    print("Done.")

@app.local_entrypoint()
def main():
    process_evals.remote()
