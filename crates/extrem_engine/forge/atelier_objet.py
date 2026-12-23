# SPDX-License-Identifier: GPL-3.0-or-later
"""Build one object from a validated plan, inside the 3D modelling host.

The Studio checks the plan before this script runs and checks the exported file
after it. The plan is data: nothing in it is ever evaluated as code, and the
script only writes to the paths given on its command line.

Plans use the engine's axes (Y up, metres, degrees). The host uses Z up, so
every vector goes through `host()` and the exporter converts back.
"""
import argparse
import json
import math
import sys
import zlib
from pathlib import Path

import bpy  # First: the other host modules need it.
import bmesh
import numpy as np
from mathutils import Euler, Matrix, Quaternion, Vector

FPS = 30
SHARP = math.radians(35)
MAX_TRIANGLES = 60000
# Engine axes to host axes: (x, y, z) becomes (x, -z, y).
BASIS = Matrix(((1, 0, 0, 0), (0, 0, -1, 0), (0, 1, 0, 0), (0, 0, 0, 1)))


def arguments():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plan", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--source", type=Path)
    parser.add_argument("--preview", type=Path)
    return parser.parse_args(sys.argv[sys.argv.index("--") + 1:])


def host(matrix):
    return BASIS @ matrix @ BASIS.inverted()


def rotation(degrees):
    return Euler([math.radians(v) for v in degrees], "XYZ").to_matrix().to_4x4()


def placed(position, degrees):
    return Matrix.Translation(position) @ rotation(degrees)


# --- Shapes -----------------------------------------------------------------
# Each builder returns vertices and faces in engine axes, wound outwards.

def box(size):
    x, y, z = (v / 2 for v in size)
    vertices = [(sx * x, sy * y, sz * z) for sx in (-1, 1) for sy in (-1, 1) for sz in (-1, 1)]
    faces = [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)]
    return vertices, faces


def revolve(profile, segments):
    """Turn (radius, height) points about the vertical axis."""
    vertices, rings = [], []
    for radius, height in profile:
        if radius < 1e-6:
            rings.append([len(vertices)] * segments)
            vertices.append((0, height, 0))
        else:
            rings.append(list(range(len(vertices), len(vertices) + segments)))
            for i in range(segments):
                a = math.tau * i / segments
                vertices.append((radius * math.cos(a), height, radius * math.sin(a)))
    faces = []
    for low, high in zip(rings, rings[1:]):
        for i in range(segments):
            j = (i + 1) % segments
            face = [low[i], high[i], high[j], low[j]]
            unique = list(dict.fromkeys(face))
            if len(unique) >= 3:
                faces.append(tuple(unique))
    if profile[0][0] >= 1e-6:
        faces.append(tuple(rings[0]))
    if profile[-1][0] >= 1e-6:
        faces.append(tuple(reversed(rings[-1])))
    return vertices, faces


def sphere(size, segments):
    half = max(4, segments // 2)
    profile = [(math.sin(math.pi * i / half), -math.cos(math.pi * i / half))
               for i in range(half + 1)]
    profile[0] = (0, -1)
    profile[-1] = (0, 1)
    vertices, faces = revolve(profile, segments)
    return [tuple(v * s / 2 for v, s in zip(p, size)) for p in vertices], faces


def torus(radius, tube, segments):
    sides = max(6, segments // 2)
    vertices, faces = [], []
    for i in range(segments):
        a = math.tau * i / segments
        for j in range(sides):
            b = math.tau * j / sides
            r = radius + tube * math.cos(b)
            vertices.append((r * math.cos(a), tube * math.sin(b), r * math.sin(a)))
    for i in range(segments):
        for j in range(sides):
            k, l = (i + 1) % segments, (j + 1) % sides
            faces.append((i * sides + j, i * sides + l, k * sides + l, k * sides + j))
    return vertices, faces


def extrude(outline, depth):
    n = len(outline)
    vertices = [(x, y, -depth / 2) for x, y in outline] + [(x, y, depth / 2) for x, y in outline]
    faces = [tuple(reversed(range(n))), tuple(range(n, 2 * n))]
    faces += [(i, (i + 1) % n, (i + 1) % n + n, i + n) for i in range(n)]
    return vertices, faces


def curve(points, steps):
    """Smooth path through every point."""
    points = [Vector(p) for p in points]
    result = []
    for i in range(len(points) - 1):
        a = points[max(i - 1, 0)]
        b, c = points[i], points[i + 1]
        d = points[min(i + 2, len(points) - 1)]
        for k in range(steps):
            t = k / steps
            result.append(0.5 * (2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t ** 2
                                 + (3 * b - a - 3 * c + d) * t ** 3))
    result.append(points[-1])
    return result


def tube(path, radius, segments, smooth):
    points = curve(path, 6) if smooth and len(path) > 2 else [Vector(p) for p in path]
    vertices, faces = [], []
    frame = None
    for i, point in enumerate(points):
        before = (point - points[i - 1]).normalized() if i else None
        after = (points[i + 1] - point).normalized() if i + 1 < len(points) else None
        tangent = (before + after) if before and after else (before or after)
        if tangent.length < 1e-6:
            tangent = after
        tangent.normalize()
        if frame is None:
            side = Vector((0, 0, 1)) if abs(tangent.z) < 0.9 else Vector((1, 0, 0))
            normal = tangent.cross(side).normalized()
        else:
            # Carry the previous frame along the path so the tube never twists.
            normal = (frame[0].rotation_difference(tangent) @ frame[1]).normalized()
        frame = (tangent, normal)
        binormal = tangent.cross(normal)
        # Widen the ring at corners to keep the section constant.
        widen = 1.0
        if before and after:
            widen = 1 / max(0.35, before.dot(tangent))
        for k in range(segments):
            a = math.tau * k / segments
            offset = normal * math.cos(a) + binormal * math.sin(a)
            vertices.append(tuple(point + offset * radius * widen))
    for i in range(len(points) - 1):
        for k in range(segments):
            j = (k + 1) % segments
            a, b = i * segments, (i + 1) * segments
            faces.append((a + k, a + j, b + j, b + k))
    faces.append(tuple(reversed(range(segments))))
    last = (len(points) - 1) * segments
    faces.append(tuple(range(last, last + segments)))
    return vertices, faces


def geometry(shape):
    kind = shape["kind"]
    if kind == "box":
        return box(shape["size"])
    if kind == "cylinder":
        h, r = shape["height"] / 2, shape["radius"]
        return revolve([(r, -h), (shape["radius_top"], h)], shape["segments"])
    if kind == "sphere":
        return sphere(shape["size"], shape["segments"])
    if kind == "torus":
        return torus(shape["radius"], shape["tube"], shape["segments"])
    if kind == "extrude":
        return extrude(shape["outline"], shape["depth"])
    if kind == "lathe":
        return revolve(shape["profile"], shape["segments"])
    if kind == "tube":
        return tube(shape["path"], shape["radius"], shape["segments"], shape["smooth"])
    raise ValueError("unknown shape")


def make_mesh(name, shape, matrix):
    vertices, faces = geometry(shape)
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata([matrix @ Vector(v) for v in vertices], [], faces)
    mesh.validate()
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(mesh)
    bm.free()
    return mesh


def modelled(part):
    """Part geometry in its own frame: shape, cuts, then bevel."""
    scene = bpy.context.scene
    offset = Matrix.Translation(part["offset"])
    obj = bpy.data.objects.new("forme", make_mesh("forme", part["shape"], offset))
    scene.collection.objects.link(obj)
    cutters = []
    for cut in part["cuts"]:
        matrix = offset @ placed(cut["position"], cut["rotation"])
        cutter = bpy.data.objects.new("coupe", make_mesh("coupe", cut["shape"], matrix))
        scene.collection.objects.link(cutter)
        cutters.append(cutter)
        modifier = obj.modifiers.new("coupe", "BOOLEAN")
        modifier.operation = "DIFFERENCE"
        modifier.solver = "EXACT"
        modifier.object = cutter
    if part["bevel"] > 0:
        modifier = obj.modifiers.new("biseau", "BEVEL")
        modifier.width = part["bevel"]
        modifier.segments = 2
        modifier.limit_method = "ANGLE"
        modifier.angle_limit = SHARP
        modifier.use_clamp_overlap = True
    graph = bpy.context.evaluated_depsgraph_get()
    graph.update()
    mesh = bpy.data.meshes.new_from_object(obj.evaluated_get(graph))
    for item in [obj, *cutters]:
        bpy.data.objects.remove(item)
    if not mesh.polygons:
        raise ValueError(f"part {part['name']} is empty after its cuts")
    return mesh


# --- Surfaces ---------------------------------------------------------------

def noise(size, cells_u, cells_v, rng):
    """Smooth random field that repeats at the image borders."""
    grid = rng.random((cells_v, cells_u))
    u = np.arange(size) * cells_u / size
    v = np.arange(size) * cells_v / size
    iu, iv = u.astype(int), v.astype(int)
    fu, fv = u - iu, v - iv
    fu, fv = fu * fu * (3 - 2 * fu), (fv * fv * (3 - 2 * fv))[:, None]
    ju, jv = (iu + 1) % cells_u, (iv + 1) % cells_v
    top = grid[iv][:, iu] * (1 - fu) + grid[iv][:, ju] * fu
    low = grid[jv][:, iu] * (1 - fu) + grid[jv][:, ju] * fu
    return top * (1 - fv) + low * fv


def layers(size, u, v, rng, octaves=4):
    total, weight = np.zeros((size, size)), 0
    for i in range(octaves):
        if u << i > size or v << i > size:
            break
        total += noise(size, u << i, v << i, rng) * 0.5 ** i
        weight += 0.5 ** i
    return total / weight


def pattern(kind, size, rng):
    """Mix towards the second colour, height, and height strength."""
    u = np.arange(size) / size
    grid_u, grid_v = np.meshgrid(u, u)
    fine = layers(size, 32, 32, rng, 3)
    if kind in ("wood", "planks"):
        warp = layers(size, 2, 6, rng, 3)
        rings = 0.5 + 0.5 * np.sin(math.tau * (grid_v * 9 + warp * 3.2))
        fibre = noise(size, 4, min(128, size // 2), rng)
        mix = 0.62 * rings ** 2 + 0.38 * fibre
        height = 0.6 * fibre + 0.4 * rings
        if kind == "planks":
            row = np.floor(grid_v * 4).astype(int) % 4
            tone = rng.random(4)[row]
            edge = np.abs(grid_v * 4 % 1 - 0.5) * 2
            groove = np.clip((edge - 0.95) / 0.05, 0, 1)
            mix = np.clip(mix * 0.75 + tone * 0.3 + groove * 0.6, 0, 1)
            height = height * 0.35 - groove * 1.6
            return mix, height, 1.4
        return mix, height, 0.5
    if kind == "stone":
        base = layers(size, 3, 3, rng, 6)
        return np.clip(base * 1.5 - 0.25, 0, 1), base + 0.35 * fine, 2.2
    if kind == "bricks":
        rows = 8
        row = np.floor(grid_v * rows).astype(int)
        shifted = (grid_u * 4 + 0.5 * (row % 2)) % 4
        column = np.floor(shifted).astype(int)
        joint = np.maximum(np.abs(shifted % 1 - 0.5) * 2 - 0.93,
                           (np.abs(grid_v * rows % 1 - 0.5) * 2 - 0.86) * 0.5) / 0.07
        joint = np.clip(joint, 0, 1)
        tone = rng.random((rows, 4))[row, column]
        return np.clip(joint + (1 - joint) * (tone * 0.3 + fine * 0.2), 0, 1), \
            (1 - joint) * (1 + 0.2 * fine), 2.0
    if kind == "metal":
        brushed = noise(size, 3, size // 2, rng) * 0.6 + noise(size, 8, size // 4, rng) * 0.4
        return brushed * 0.5 + 0.3 * layers(size, 2, 2, rng), brushed, 0.18
    if kind == "rust":
        spots = np.clip(layers(size, 4, 4, rng, 6) * 3 - 1.2, 0, 1)
        return spots, 0.5 * spots + 0.5 * spots * fine, 1.2
    if kind == "fabric":
        threads = 48
        warp = np.sin(math.tau * grid_u * threads) * np.where(
            np.floor(grid_v * threads * 2) % 2, 1, -1)
        weft = np.sin(math.tau * grid_v * threads)
        weave = 0.5 + 0.25 * (warp + weft)
        return np.clip(weave * 0.6 + fine * 0.4, 0, 1), weave, 0.7
    if kind == "marble":
        warp = layers(size, 3, 3, rng, 6)
        veins = np.abs(np.sin(math.tau * (grid_u + grid_v + warp * 1.7)))
        return (1 - veins) ** 5, np.zeros((size, size)), 0.0
    raise ValueError("unknown pattern")


def linear(channel):
    return channel / 12.92 if channel <= 0.04045 else ((channel + 0.055) / 1.055) ** 2.4


def image(name, pixels, space):
    size = pixels.shape[0]
    rgba = np.ones((size, size, 4), dtype=np.float32)
    rgba[:, :, :3] = pixels
    result = bpy.data.images.new(name, size, size, alpha=False)
    result.colorspace_settings.name = space
    result.pixels.foreach_set(rgba.ravel())
    result.update()
    result.pack()
    return result


def surface(plan, size):
    material = bpy.data.materials.new(plan["name"])
    material.use_nodes = True
    tree = material.node_tree
    shader = next(n for n in tree.nodes if n.type == "BSDF_PRINCIPLED")
    first, second = plan["color"], plan["color2"]
    shader.inputs["Base Color"].default_value = (*(linear(v) for v in first), 1)
    shader.inputs["Metallic"].default_value = plan["metallic"]
    shader.inputs["Roughness"].default_value = plan["roughness"]
    if plan["emission"] > 0:
        shader.inputs["Emission Color"].default_value = (*(linear(v) for v in first), 1)
        shader.inputs["Emission Strength"].default_value = plan["emission"]
    if plan["transmission"] > 0:
        shader.inputs["Transmission Weight"].default_value = plan["transmission"]
    if plan["pattern"] == "plain":
        return material
    rng = np.random.default_rng(zlib.crc32(plan["name"].encode()))
    mix, height, strength = pattern(plan["pattern"], size, rng)
    mix = np.clip(mix, 0, 1)[:, :, None]
    colour = np.array(first) * (1 - mix) + np.array(second) * mix
    node = tree.nodes.new("ShaderNodeTexImage")
    node.image = image(plan["name"] + " couleur", colour, "sRGB")
    tree.links.new(node.outputs["Color"], shader.inputs["Base Color"])
    if strength > 0:
        # Pixel rows run upwards, like the V coordinate.
        slope_u = (np.roll(height, -1, 1) - np.roll(height, 1, 1)) * strength
        slope_v = (np.roll(height, -1, 0) - np.roll(height, 1, 0)) * strength
        normal = np.dstack([-slope_u, -slope_v, np.ones_like(height)])
        normal /= np.linalg.norm(normal, axis=2, keepdims=True)
        node = tree.nodes.new("ShaderNodeTexImage")
        node.image = image(plan["name"] + " relief", normal * 0.5 + 0.5, "Non-Color")
        bump = tree.nodes.new("ShaderNodeNormalMap")
        tree.links.new(node.outputs["Color"], bump.inputs["Color"])
        tree.links.new(bump.outputs["Normal"], shader.inputs["Normal"])
    return material


def unwrap(mesh, scale, seed):
    """Project each face along its main axis, the grain along the part."""
    coordinates = np.empty(len(mesh.vertices) * 3, dtype=np.float32)
    mesh.vertices.foreach_get("co", coordinates)
    coordinates = coordinates.reshape(-1, 3)
    extent = np.ptp(coordinates, axis=0)
    rng = np.random.default_rng(seed)
    shift = rng.random(2)
    layer = mesh.uv_layers.new(name="UVMap")
    for polygon in mesh.polygons:
        axis = max(range(3), key=lambda i: abs(polygon.normal[i]))
        a, b = (i for i in range(3) if i != axis)
        if extent[b] > extent[a]:
            a, b = b, a
        for corner in polygon.loop_indices:
            p = coordinates[mesh.loops[corner].vertex_index]
            layer.data[corner].uv = (p[a] / scale + shift[0], p[b] / scale + shift[1])


# --- Assembly ---------------------------------------------------------------

def copies(part, local):
    """Placement of every repetition of a part, in the part's frame."""
    result = [Matrix.Identity(4)]
    if part["array"]:
        step, turn = Vector(part["array"]["step"]), part["array"]["turn"]
        result = [rotation([v * i for v in turn]) @ Matrix.Translation(step * i)
                  for i in range(part["array"]["count"])]
    if part["mirror"]:
        # The mirror plane passes through the origin of the parent.
        flip = Matrix.Diagonal([-1 if a == part["mirror"] else 1 for a in "xyz"] + [1])
        result += [local.inverted() @ flip @ local @ m for m in result]
    return result


def bounds(points):
    low = [min(p[i] for p in points) for i in range(3)]
    high = [max(p[i] for p in points) for i in range(3)]
    return ([(a + b) / 2 for a, b in zip(low, high)],
            [max((b - a) / 2, 0.005) for a, b in zip(low, high)])


def assemble(plan):
    parts = {p["name"]: p for p in plan["parts"]}
    moving = {t["part"] for a in plan["animations"] for t in a["tracks"]}
    materials = [m["name"] for m in plan["materials"]]
    textured = sum(m["pattern"] != "plain" for m in plan["materials"])
    size = 512 if textured <= 2 else 256
    surfaces = [surface(m, size) for m in plan["materials"]]
    local = {n: placed(p["position"], p["rotation"]) for n, p in parts.items()}

    def owner(name):
        """Node that carries a part, and the part's place in that node."""
        matrix = Matrix.Identity(4)
        while name is not None and name not in moving:
            matrix = local[name] @ matrix
            name = parts[name]["parent"]
        return name, matrix

    groups = {None: bmesh.new(), **{n: bmesh.new() for n in parts if n in moving}}
    solids = []
    for index, (name, part) in enumerate(parts.items()):
        base = modelled(part)
        node, matrix = owner(name)
        material = materials.index(part["material"])
        for k, copy in enumerate(copies(part, local[name])):
            mesh = base.copy()
            unwrap(mesh, plan["materials"][material]["scale"], index * 1000 + k)
            full = matrix @ copy
            mesh.transform(full)
            if full.determinant() < 0:
                mesh.flip_normals()
            if part["solid"]:
                centre, half = bounds([v.co for v in mesh.vertices])
                solids.append({"node": node or "objet", "center": centre, "half": half})
            for polygon in mesh.polygons:
                polygon.material_index = material
                polygon.use_smooth = True
            groups[node].from_mesh(mesh)

    objects = {}
    triangles = 0
    for name, bm in groups.items():
        bm.normal_update()
        for edge in bm.edges:
            edge.smooth = edge.is_manifold and edge.calc_face_angle(math.pi) < SHARP
        triangles += sum(len(f.verts) - 2 for f in bm.faces)
        mesh = None
        if bm.faces:
            mesh = bpy.data.meshes.new(name or "objet")
            bm.transform(BASIS)
            used = sorted({f.material_index for f in bm.faces})
            for face in bm.faces:
                face.material_index = used.index(face.material_index)
            bm.to_mesh(mesh)
            for i in used:
                mesh.materials.append(surfaces[i])
            if hasattr(mesh, "use_auto_smooth"):
                mesh.use_auto_smooth = True
                mesh.auto_smooth_angle = math.pi
        bm.free()
        obj = bpy.data.objects.new(name or "objet", mesh)
        bpy.context.scene.collection.objects.link(obj)
        objects[name] = obj
    if triangles > MAX_TRIANGLES:
        raise ValueError(f"{triangles} triangles, the limit is {MAX_TRIANGLES}")

    rest = {None: Matrix.Identity(4)}
    for name in moving:
        parent, matrix = owner(parts[name]["parent"])
        rest[name] = matrix @ local[name]
        objects[name].parent = objects[parent]
        objects[name].matrix_local = host(rest[name])
    return objects, rest, merge(solids)


def merge(solids, limit=64):
    """Keep the largest boxes when a detailed object has too many."""
    solids.sort(key=lambda s: -s["half"][0] * s["half"][1] * s["half"][2])
    return solids[:limit]


# --- Motion -----------------------------------------------------------------

def ease(name, t):
    return t * t * (3 - 2 * t) if name == "smooth" else t


def samples(keys, easing, channel):
    """Times and values dense enough for linear playback."""
    result = []
    for (t0, a), (t1, b) in zip(keys, keys[1:]):
        steps = 1
        if easing == "smooth" and a != b:
            steps = max(1, math.ceil((t1 - t0) * FPS))
        if channel == "rotation":
            steps = max(steps, math.ceil(abs(b - a) / 45))
        for i in range(steps):
            k = ease(easing, i / steps)
            value = a + (b - a) * k if channel == "rotation" else \
                [x + (y - x) * k for x, y in zip(a, b)]
            result.append((t0 + (t1 - t0) * i / steps, value))
    result.append(tuple(keys[-1]))
    return result


def animate(plan, objects, rest):
    scene = bpy.context.scene
    scene.render.fps = FPS
    scene.frame_start = 0
    scene.frame_end = max([1] + [math.ceil(a["duration"] * FPS) for a in plan["animations"]])
    for animation in plan["animations"]:
        by_part = {}
        for track in animation["tracks"]:
            by_part.setdefault(track["part"], []).append(track)
        for name, tracks in by_part.items():
            obj = objects[name]
            obj.rotation_mode = "QUATERNION"
            obj.animation_data_create()
            action = bpy.data.actions.new(f"{animation['name']} {name}")
            obj.animation_data.action = action
            origin, turn, _ = rest[name].decompose()
            for track in tracks:
                channel = track["channel"]
                keys = [(k["t"], k["value"]) for k in track["keys"]]
                if keys[-1][0] < animation["duration"]:
                    keys.append((animation["duration"], keys[-1][1]))
                previous = None
                for time, value in samples(keys, track["easing"], channel):
                    frame = time * FPS
                    if channel == "rotation":
                        spin = Quaternion(Vector(track["axis"]).normalized(), math.radians(value))
                        q = host((turn @ spin).to_matrix().to_4x4()).to_quaternion()
                        if previous is not None and previous.dot(q) < 0:
                            q.negate()
                        previous = q
                        obj.rotation_quaternion = q
                        path = "rotation_quaternion"
                    elif channel == "position":
                        obj.location = BASIS @ (origin + turn @ Vector(value))
                        path = "location"
                    else:
                        x, y, z = value
                        obj.scale = (x, z, y)
                        path = "scale"
                    obj.keyframe_insert(path, frame=frame)
            for curve_ in curves(action):
                for key in curve_.keyframe_points:
                    key.interpolation = "LINEAR"
            strip_track = obj.animation_data.nla_tracks.new()
            strip_track.name = animation["name"]
            strip = strip_track.strips.new(animation["name"], 0, action)
            strip.extrapolation = "NOTHING"
            strip_track.mute = True
            obj.animation_data.action = None
            obj.matrix_local = host(rest[name])


def curves(action):
    if hasattr(action, "fcurves"):
        return list(action.fcurves)
    return [c for layer in action.layers for strip in layer.strips
            for bag in strip.channelbags for c in bag.fcurves]


# --- Output -----------------------------------------------------------------

def export(path):
    bpy.ops.export_scene.gltf(
        filepath=str(path), export_format="GLB", export_yup=True, export_apply=False,
        export_extras=True, export_cameras=False, export_lights=False,
        export_image_format="JPEG", export_animations=True,
        export_animation_mode="NLA_TRACKS", export_force_sampling=False,
        export_skins=False, export_morph=False)


def pose(plan, objects, rest, animation, time):
    """Set the animated parts by hand for a still picture."""
    for name in objects:
        if name is not None:
            objects[name].matrix_local = host(rest[name])
    if animation is None:
        return
    for track in animation["tracks"]:
        keys = [(k["t"], k["value"]) for k in track["keys"]]
        value = keys[-1][1]
        for (t0, a), (t1, b) in zip(keys, keys[1:]):
            if t0 <= time <= t1:
                k = ease(track["easing"], (time - t0) / (t1 - t0))
                value = a + (b - a) * k if track["channel"] == "rotation" else \
                    [x + (y - x) * k for x, y in zip(a, b)]
                break
        if track["channel"] == "rotation":
            change = Quaternion(Vector(track["axis"]).normalized(),
                                math.radians(value)).to_matrix().to_4x4()
        elif track["channel"] == "position":
            change = Matrix.Translation(value)
        else:
            change = Matrix.Diagonal([*value, 1])
        obj = objects[track["part"]]
        obj.matrix_local = obj.matrix_local @ host(change)


def render(plan, objects, rest, prefix):
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 32
    scene.cycles.max_bounces = 5
    scene.cycles.use_denoising = True
    scene.render.resolution_x, scene.render.resolution_y = 512, 384
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "PNG"
    scene.view_settings.view_transform = "Standard"
    world = bpy.data.worlds.new("fond")
    world.use_nodes = True
    background = next(n for n in world.node_tree.nodes if n.type == "BACKGROUND")
    background.inputs[0].default_value = (0.55, 0.65, 0.8, 1)
    background.inputs[1].default_value = 0.6
    scene.world = world
    light = bpy.data.objects.new("soleil", bpy.data.lights.new("soleil", "SUN"))
    light.data.energy = 3
    light.data.angle = 0.1
    light.rotation_euler = (math.radians(48), 0, math.radians(-35))
    scene.collection.objects.link(light)
    meshes = [o for o in objects.values() if o.type == "MESH"]

    moments = [(None, 0)]
    if plan["animations"]:
        chosen = plan["behavior"]["animation"]
        animation = next((a for a in plan["animations"] if a["name"] == chosen),
                         plan["animations"][0])
        still = 1 if plan["behavior"]["trigger"] == "proximity" else 0.4
        moments.append((animation, animation["duration"] * still))
    corners = []
    for animation, time in moments:
        pose(plan, objects, rest, animation, time)
        bpy.context.view_layer.update()
        corners += [o.matrix_world @ Vector(c) for o in meshes for c in o.bound_box]
    low = Vector([min(c[i] for c in corners) for i in range(3)])
    high = Vector([max(c[i] for c in corners) for i in range(3)])
    centre, radius = (low + high) / 2, max((high - low).length / 2, 0.01)
    ground = bpy.data.meshes.new("sol")
    r = radius * 30
    ground.from_pydata([(-r, -r, low.z), (r, -r, low.z), (r, r, low.z), (-r, r, low.z)], [],
                       [(0, 1, 2, 3)])
    scene.collection.objects.link(bpy.data.objects.new("sol", ground))
    camera = bpy.data.objects.new("vue", bpy.data.cameras.new("vue"))
    camera.data.angle = math.radians(35)
    direction = Vector((0.55, -1, 0.42)).normalized()
    camera.location = centre + direction * radius / math.sin(math.radians(13.2))
    camera.rotation_euler = direction.to_track_quat("Z", "Y").to_euler()
    camera.data.clip_start = radius * 0.01
    camera.data.clip_end = radius * 200
    scene.collection.objects.link(camera)
    scene.camera = camera
    for i, (animation, time) in enumerate(moments):
        pose(plan, objects, rest, animation, time)
        scene.render.filepath = f"{prefix}-{i}.png"
        try:
            bpy.ops.render.render(write_still=True)
        except RuntimeError:
            # Some builds ship without a denoiser.
            scene.cycles.use_denoising = False
            bpy.ops.render.render(write_still=True)


def main():
    args = arguments()
    plan = json.loads(args.plan.read_text("utf-8"))
    bpy.ops.wm.read_factory_settings(use_empty=True)
    if not hasattr(bpy.types, "EXPORT_SCENE_OT_gltf"):
        import addon_utils
        addon_utils.enable("io_scene_gltf2")
    objects, rest, solids = assemble(plan)
    animate(plan, objects, rest)
    behavior = {"version": 1, "trigger": plan["behavior"]["trigger"], "solids": solids}
    if plan["behavior"]["animation"]:
        behavior["clip"] = plan["behavior"]["animation"]
    if plan["behavior"]["trigger"] == "proximity":
        behavior["distance"] = plan["behavior"]["distance"]
    bpy.context.scene["extrem.object"] = json.dumps(behavior)
    export(args.output)
    if args.source:
        bpy.ops.wm.save_as_mainfile(filepath=str(args.source), compress=True)
    if args.preview:
        try:
            render(plan, objects, rest, str(args.preview))
        except Exception as error:  # The object is complete without its pictures.
            print(f"EXTREM_OBJET_SANS_IMAGE {error}")
    print("EXTREM_OBJET_OK")


# A failure must reach the caller whatever the host does with exceptions.
try:
    main()
except Exception as error:
    print(f"EXTREM_OBJET_ERREUR {type(error).__name__}: {error}", flush=True)
    raise
