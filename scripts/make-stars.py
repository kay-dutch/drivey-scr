#!/usr/bin/env python3
"""Make crates/drivey-core/src/stars.txt, the night sky's real stars, from
the HYG star database (https://github.com/astronexus/HYG-Database, CC BY-SA
4.0): every star brighter than magnitude 5.0, as right ascension and
declination (degrees, J2000) and visual magnitude.

    python3 scripts/make-stars.py path/to/hygdata_v41.csv
"""

import csv
import sys
from pathlib import Path

LIMIT = 5.0
OUT = Path(__file__).resolve().parent.parent / "crates/drivey-core/src/stars.txt"


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    rows = []
    with open(sys.argv[1], newline="") as f:
        for row in csv.DictReader(f):
            if row["proper"] == "Sol" or not row["mag"]:
                continue
            mag = float(row["mag"])
            if mag <= LIMIT:
                rows.append((float(row["ra"]) * 15.0, float(row["dec"]), mag))
    rows.sort(key=lambda r: r[2])
    with open(OUT, "w") as f:
        f.write(
            "# Right ascension, declination (degrees, J2000) and visual magnitude\n"
            f"# of every star brighter than {LIMIT}, brightest first. From the HYG\n"
            "# database v4.1 by David Nash (astronexus), CC BY-SA 4.0,\n"
            "# https://github.com/astronexus/HYG-Database; made by\n"
            "# scripts/make-stars.py.\n"
        )
        for ra, dec, mag in rows:
            f.write(f"{ra:.3f} {dec:.3f} {mag:.2f}\n")
    print(f"{len(rows)} stars to {OUT}")


if __name__ == "__main__":
    main()
