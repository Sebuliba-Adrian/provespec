# @spec:REQ-001
def export_widgets(widgets):
    return "id,name\n" + "\n".join(f"{w.id},{w.name}" for w in widgets)
