"""Word error rate of each model on Polish recordings. Usage: wer.py suiteData.json outputs/"""
import json, pathlib, re, sys

def words(text):
    return re.sub(r"[^\w\s]", " ", text.lower()).split()

def errors(ref, hyp):
    row = list(range(len(hyp) + 1))
    for i, r in enumerate(ref, 1):
        last, row[0] = row[0], i
        for j, h in enumerate(hyp, 1):
            last, row[j] = row[j], min(row[j] + 1, row[j - 1] + 1, last + (r != h))
    return row[-1]

suite = json.load(open(sys.argv[1]))["recordings"]
for path in sorted(pathlib.Path(sys.argv[2]).glob("*.txt")):
    model, index = path.stem.rsplit("-", 1)
    ref, text = suite[int(index)]["reference"], path.read_text().strip()
    e, n = errors(words(ref), words(text)), len(words(ref))
    print(f"::notice title={model} nagranie {index}::WER {100 * e / n:.1f}% ({e}/{n})")
    print(f"REF: {ref}\nHYP: {text}\n")
