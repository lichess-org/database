# /// script
# requires-python = ">=3.12"
# dependencies = ["modal"]
# ///
import modal

app = modal.App("lichess-openings")
image = (modal.Image.debian_slim(python_version="3.12").apt_install("git", "make", "libcairo2-dev").pip_install("datasets", "huggingface_hub", "python-chess", "cairosvg", "Pillow"))

@app.function(image=image, cpu=4, memory=4096, timeout=600, secrets=[modal.Secret.from_name("huggingface-secret-2")])
def process_openings():
    import os, subprocess
    os.environ["HF_XET_HIGH_PERFORMANCE"] = "1"
    import chess, chess.svg, cairosvg, io
    from PIL import Image
    from datasets import load_dataset, concatenate_datasets

    subprocess.run(["git", "clone", "https://github.com/lichess-org/chess-openings.git", "/tmp/chess-openings"], check=True)
    subprocess.run(["make", "all"], cwd="/tmp/chess-openings", check=True)

    def svg_to_pil(svg_content):
        png_data = cairosvg.svg2png(bytestring=svg_content, output_height=512, output_width=512)
        return Image.open(io.BytesIO(png_data))

    splits = []
    for vol in "abcde":
        ds = load_dataset("csv", data_files=f"/tmp/chess-openings/dist/{vol}.tsv", split="train", sep="\t")
        ds = ds.add_column("eco-volume", len(ds) * [vol.upper()])
        splits.append(ds)

    dset = concatenate_datasets(splits)
    dset = dset.select_columns(["eco-volume", "eco", "name", "pgn", "uci", "epd"])

    dset = dset.map(lambda row: {"img": svg_to_pil(chess.svg.board(chess.Board(row["epd"])))}, num_proc=4)
    dset = dset.select_columns(["eco-volume", "eco", "name", "img", "pgn", "uci", "epd"])

    dset.push_to_hub("Lichess/chess-openings")

@app.local_entrypoint()
def main():
    process_openings.remote()
