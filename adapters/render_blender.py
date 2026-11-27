"""Split the existing Painter materials by their used UDIM tiles for rendering."""

from collections import Counter, defaultdict
from math import floor, isfinite
from pathlib import Path
import json
import sys

import bpy


CHANNELS = {
    "BaseColor": "Base Color",
    "Metallic": "Metallic",
    "Roughness": "Roughness",
    "Normal": "Normal",
}


def import_painter(path):
    if path.suffix.lower() == ".fbx":
        result = bpy.ops.import_scene.fbx(filepath=str(path), use_image_search=False)
    else:
        result = bpy.ops.wm.obj_import(filepath=str(path))
    if "FINISHED" not in result:
        raise ValueError(f"Could not import {path}")
    objects = [obj for obj in bpy.data.objects if obj.type == "MESH" and obj.data.polygons]
    if not objects:
        raise ValueError(f"No polygon mesh in {path}")
    return objects


def used_slot_names(objects):
    names = set()
    for obj in objects:
        slots = [slot.material for slot in obj.material_slots] or [None]
        for face in obj.data.polygons:
            material = slots[face.material_index]
            names.add(material.name if material is not None else "Default")
    return names


def png_aliases(mapping, slot_names):
    names = {name.casefold(): name for name in slot_names}
    if len(names) != len(slot_names):
        raise ValueError("Painter slots differ only in letter case: " + ", ".join(sorted(slot_names)))
    result = {}
    for name, target in mapping.items():
        slot = names.get(name.casefold())
        if slot is None:
            raise ValueError(f"Unknown Painter slot {name}. Found: {', '.join(sorted(slot_names))}")
        if slot in result:
            raise ValueError(f"Duplicate PNG Texture Set alias for {name}")
        result[slot] = target
    return result


class PainterImages:
    def __init__(self, folder, mesh_name):
        self.mesh_prefix = mesh_name.casefold() + "_"
        self.files = defaultdict(list)
        if folder is not None:
            for path in sorted(folder.iterdir()):
                if path.is_file() and path.suffix.casefold() == ".png":
                    self.files[path.name.casefold()].append(path)

    def find_name(self, filename):
        name = filename.casefold()
        matches = self.files.get(self.mesh_prefix + name) or self.files.get(name)
        if matches is None:
            suffix = "_" + name
            matches = [path for key, paths in self.files.items() if key.endswith(suffix)
                       for path in paths]
        if len(matches) > 1:
            raise ValueError(f"Ambiguous Painter PNG for {filename}: {matches}")
        return matches[0] if matches else None

    def maps(self, slot, tile):
        paths = {}
        for channel in CHANNELS:
            paths[channel] = self.find_name(f"{slot}_{channel}.{tile}.png")
            if paths[channel] is None and tile == 1001:
                paths[channel] = self.find_name(f"{slot}_{channel}.png")
        return paths


def localize_face_uv(uv_data, face, obj):
    coords = [tuple(uv_data[i].uv) for i in face.loop_indices]
    if not all(isfinite(axis) for uv in coords for axis in uv):
        raise ValueError(f"Non-finite UV in {obj.name}, face {face.index}")
    epsilon = 1e-6
    u, v = (floor(min(uv[axis] for uv in coords) + epsilon) for axis in range(2))
    if (u < 0 or u > 9 or v < 0 or
            any(x > u + 1 + epsilon or y > v + 1 + epsilon for x, y in coords)):
        raise ValueError(f"Painter face crosses or exceeds UDIM tiles: {obj.name}, face {face.index}")
    for corner, (x, y) in zip(face.loop_indices, coords):
        uv_data[corner].uv = (max(0.0, min(1.0, x - u)), max(0.0, min(1.0, y - v)))
    return 1001 + u + 10 * v


def flip_green(normal_color):
    nodes = normal_color.node.id_data.nodes
    links = normal_color.node.id_data.links
    rgb = normal_color.links[0].from_socket
    separate = nodes.new("ShaderNodeSeparateColor")
    flip = nodes.new("ShaderNodeMath")
    flip.operation = "SUBTRACT"
    flip.inputs[0].default_value = 1.0
    combine = nodes.new("ShaderNodeCombineColor")
    links.new(rgb, separate.inputs["Color"])
    links.new(separate.outputs["Green"], flip.inputs[1])
    links.new(separate.outputs["Red"], combine.inputs["Red"])
    links.new(flip.outputs[0], combine.inputs["Green"])
    links.new(separate.outputs["Blue"], combine.inputs["Blue"])
    links.new(combine.outputs["Color"], normal_color)


def material_with_maps(slot, tile, original, maps):
    label = f"{slot}_{tile}"
    material = original.copy() if original is not None else bpy.data.materials.new(label)
    material.name = label
    if not any(maps.values()):
        return material, None

    material.use_nodes = True
    nodes = material.node_tree.nodes
    links = material.node_tree.links
    principled = next((node for node in nodes if node.type == "BSDF_PRINCIPLED"), None)
    if principled is None:
        principled = nodes.new("ShaderNodeBsdfPrincipled")
    output = next((node for node in nodes if node.type == "OUTPUT_MATERIAL" and node.is_active_output), None)
    if output is None:
        output = nodes.new("ShaderNodeOutputMaterial")
    links.new(principled.outputs["BSDF"], output.inputs["Surface"])
    normal_color = None
    for i, (channel, path) in enumerate(maps.items()):
        if path is None:
            continue
        texture = nodes.new("ShaderNodeTexImage")
        texture.label = channel
        texture.location = (-530, 350 - i * 280)
        texture.extension = "EXTEND"
        texture.image = bpy.data.images.load(str(path), check_existing=True)
        texture.image.colorspace_settings.name = "sRGB" if channel == "BaseColor" else "Non-Color"
        color = texture.outputs["Color"]
        if channel == "Normal":
            normal = nodes.new("ShaderNodeNormalMap")
            normal_color = normal.inputs["Color"]
            links.new(color, normal_color)
            color = normal.outputs["Normal"]
        links.new(color, principled.inputs[CHANNELS[channel]])
    return material, normal_color


def split_materials(objects, images, aliases):
    materials = {}
    map_cache = {}
    face_counts = Counter()
    normal_inputs = []
    for obj in objects:
        if obj.data.users > 1:
            obj.data = obj.data.copy()
        mesh = obj.data
        originals = [slot.material for slot in obj.material_slots] or [None]
        uv_layer = mesh.uv_layers.active
        if uv_layer is None:
            raise ValueError(f"Painter mesh has no UV layer: {obj.name}")
        uv_layer.active_render = True
        uv_data = uv_layer.data
        face_materials = []
        for face in mesh.polygons:
            original = originals[face.material_index]
            slot = original.name if original is not None else "Default"
            tile = localize_face_uv(uv_data, face, obj)
            set_tile = (aliases.get(slot, slot), tile)
            if set_tile not in map_cache:
                map_cache[set_tile] = images.maps(*set_tile)
            material_key = (original, slot, tile)
            if material_key not in materials:
                material, normal_color = material_with_maps(
                    slot, tile, original, map_cache[set_tile])
                materials[material_key] = material
                if normal_color is not None:
                    normal_inputs.append(normal_color)
            material = materials[material_key]
            face_materials.append(material)
            face_counts[material.name] += 1

        indices = {material: i for i, material in enumerate(dict.fromkeys(face_materials))}
        mesh.materials.clear()
        for material in indices:
            mesh.materials.append(material)
        for face, material in zip(mesh.polygons, face_materials):
            face.material_index = indices[material]

    rows = [
        {"material": material.name, "painter_slot": slot, "udim": tile,
         "png_texture_set": aliases.get(slot, slot), "faces": face_counts[material.name]}
        for (_, slot, tile), material in materials.items()
    ]
    missing = [f"{name}_{channel}.{tile}.png" for (name, tile), maps in sorted(map_cache.items())
               for channel, path in maps.items() if path is None]
    linked = {str(path) for maps in map_cache.values() for path in maps.values() if path is not None}
    return rows, linked, missing, normal_inputs


def generate(settings):
    painter = Path(settings["painter"])
    textures = Path(settings["textures"]) if settings["textures"] else None
    bpy.ops.wm.read_factory_settings(use_empty=True)
    objects = import_painter(painter)
    aliases = png_aliases(settings["png_sets"], used_slot_names(objects))
    images = PainterImages(textures, painter.stem)
    rows, linked, missing, normal_inputs = split_materials(objects, images, aliases)

    # FBX keeps links to the original PNGs. DirectX conversion is a Blender shader operation.
    if "FINISHED" not in bpy.ops.export_scene.fbx(
        filepath=settings["fbx"], use_mesh_modifiers=False, add_leaf_bones=False,
        bake_anim=False, path_mode="RELATIVE",
    ):
        raise RuntimeError("Could not save Render.fbx")
    if settings["normal_format"] == "directx":
        for normal_color in normal_inputs:
            flip_green(normal_color)
    if "FINISHED" not in bpy.ops.wm.save_as_mainfile(filepath=settings["blend"], relative_remap=False):
        raise RuntimeError("Could not save Render.blend")

    report = {
        "material_slots": len(rows),
        "materials": sorted(rows, key=lambda row: (row["painter_slot"], row["udim"], row["material"])),
        "linked_pngs": sorted(linked),
        "missing_pngs": missing,
        "unused_pngs": sorted(path.name for paths in images.files.values() for path in paths
                              if str(path) not in linked),
    }
    Path(settings["report"]).write_text(
        json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")


if __name__ == "__main__":
    manifest = Path(sys.argv[sys.argv.index("--") + 1])
    generate(json.loads(manifest.read_text(encoding="utf-8")))
