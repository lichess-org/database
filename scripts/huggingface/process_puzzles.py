# /// script
# requires-python = ">=3.12"
# dependencies = ["modal"]
# ///

import modal

app = modal.App("lichess-puzzles")
image = modal.Image.debian_slim(python_version="3.12").pip_install("datasets", "zstandard", "huggingface_hub")

@app.function(image=image, cpu=6, memory=16384, timeout=3600, secrets=[modal.Secret.from_name("huggingface-secret-2")],)
def process_puzzles():
    import zstandard, urllib.request
    from datasets import load_dataset, Value

    urllib.request.urlretrieve("https://database.lichess.org/lichess_db_puzzle.csv.zst", "/tmp/puzzles.csv.zst")
    with open("/tmp/puzzles.csv.zst", "rb") as f_in, open("/tmp/puzzles.csv", "wb") as f_out:
        zstandard.ZstdDecompressor().copy_stream(f_in, f_out)

    dset = load_dataset("csv", data_files="/tmp/puzzles.csv", split="train")
    dset = dset.map(lambda row: {"Themes": row["Themes"].split(" ")}, num_proc=6)
    dset = dset.map(lambda row: {"OpeningTags": row["OpeningTags"].split(" ") if row["OpeningTags"] else None}, num_proc=6)
    dset = dset.map(lambda row: {"GameId": row["GameUrl"].split("lichess.org/")[-1]}, num_proc=6)
    dset = dset.select_columns(['PuzzleId', 'GameId', 'FEN', 'Moves', 'Rating', 'RatingDeviation',
                                'Popularity', 'NbPlays', 'Themes', 'OpeningTags'])
    new_features = dset.features.copy()
    new_features["Rating"] = Value(dtype="uint16")
    new_features["RatingDeviation"] = Value(dtype="uint16")
    new_features["Popularity"] = Value(dtype="int8")
    new_features["NbPlays"] = Value(dtype="uint32")
    dset = dset.cast(new_features)
    dset.push_to_hub("Lichess/chess-puzzles")

@app.local_entrypoint()
def main():
    process_puzzles.remote()
