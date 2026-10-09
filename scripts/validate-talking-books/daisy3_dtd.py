"""Checks every file of a DAISY 3 book (a folder) against its official ANSI/NISO Z39.86-2005 DTD.

    daisy3_dtd.py <book folder>
    daisy3_dtd.py --extract <DAISY Pipeline 2 folder>   (copies the DTDs out of Pipeline's modules)

The DTDs live in %LOCALAPPDATA%\\ScanMaster-dev\\validators\\dtd. Needs lxml.
Prints one line per file and "N problem(s)" last."""
import glob
import os
import sys
import zipfile

from lxml import etree

DTD_DIR = os.path.join(os.environ.get("LOCALAPPDATA", "."), "ScanMaster-dev", "validators", "dtd")
SOURCES = {
    "daisy3-utils": ["xml/dtd/ncx-2005-1.dtd", "xml/dtd/oebpkg12.dtd", "xml/dtd/resource-2005-1.dtd"],
    "dtbook-utils": ["xml/dtd/dtbook-2005-3.dtd"],
    "smil-utils": ["xml/dtd/dtbsmil-2005-2.dtd", "xml/dtd/SMIL10.dtd"],
}


def extract(pipeline_home):
    os.makedirs(DTD_DIR, exist_ok=True)
    for jar in glob.glob(os.path.join(pipeline_home, "system", "common", "org.daisy.pipeline.modules.*.jar")):
        for module, names in SOURCES.items():
            if f".modules.{module}-" in os.path.basename(jar):
                with zipfile.ZipFile(jar) as z:
                    for name in names:
                        with open(os.path.join(DTD_DIR, os.path.basename(name)), "wb") as f:
                            f.write(z.read(name))


def check(book):
    dtds = {name: etree.DTD(os.path.join(DTD_DIR, name)) for name in os.listdir(DTD_DIR)}
    by_ext = {".opf": "oebpkg12.dtd", ".ncx": "ncx-2005-1.dtd", ".res": "resource-2005-1.dtd", ".xml": "dtbook-2005-3.dtd"}
    problems = 0
    for path in sorted(glob.glob(os.path.join(book, "*"))):
        ext = os.path.splitext(path)[1].lower()
        if ext == ".smil":
            tree = etree.parse(path, etree.XMLParser(load_dtd=False, no_network=True))
            dtd = "dtbsmil-2005-2.dtd" if "dtbsmil" in (tree.docinfo.doctype or "") else "SMIL10.dtd"
        elif ext in by_ext:
            tree = etree.parse(path, etree.XMLParser(load_dtd=False, no_network=True))
            dtd = by_ext[ext]
        else:
            continue
        ok = dtds[dtd].validate(tree)
        errors = [str(e) for e in dtds[dtd].error_log.filter_from_errors()]
        problems += len(errors)
        print(f"{os.path.basename(path)} against {dtd}: {'valid' if ok else 'INVALID'}")
        for e in errors[:15]:
            print("   ", e)
    print(f"{problems} problem(s)")


if __name__ == "__main__":
    if sys.argv[1] == "--extract":
        extract(sys.argv[2])
    else:
        check(sys.argv[1])
