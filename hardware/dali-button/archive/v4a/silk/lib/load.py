import json, sys
from collections import defaultdict
SRC=None
MM=0.0254
def read_docs(path=SRC):
    docs={}
    order=[]
    for line in open(path).read().splitlines():
        if not line.strip(): continue
        head, body = map(json.loads, line.rstrip("|").split("||",1))
        if head["type"]=="DOCHEAD":
            doc=docs[body["docType"],body["uuid"]]=defaultdict(dict)
            doc['_head']=body
        else:
            doc[head["type"]][head["id"]]=body
    return docs
def pcb_doc(docs):
    (p,)=[d for (k,_),d in docs.items() if k=="PCB"]
    return p
def attrs(doc):
    return {(a["parentId"],a["key"]):a["value"] for a in doc["ATTR"].values()}
