"""Optional offline test with the InsightFace package fixture and installed weights.
Run from the root after face-model --research or with a licensed compatible pack.
"""

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import numpy as np
from workers.face_verify import analyzer, similarity
from insightface.data import get_image

im = get_image("t1")
faces = sorted(analyzer().get(im), key=lambda f: float(f.bbox[0]))
print("Face detections", len(faces))
assert len(faces) >= 2
bases = [f.normed_embedding for f in faces if f.normed_embedding is not None]
assert len(bases) > 1
scores = np.array([[similarity(a, [b]) for b in bases] for a in bases])
np.fill_diagonal(scores, -1)
print("Max different sample", round(float(np.max(scores)), 4))
assert np.max(scores) < 0.42
# Use a second detector pass at a different inference resolution, with the same official fixture.
engine = analyzer()
engine.prepare(ctx_id=-1, det_size=(512, 512))
more = sorted(engine.get(im), key=lambda f: float(f.bbox[0]))
hits = [max(similarity(f.normed_embedding, [a]) for a in bases) for f in more]
print("Second pass", len(hits), "min same", round(min(hits), 4))
assert min(hits) > 0.42
print("PASS actual ONNX recognition on package fixture")
