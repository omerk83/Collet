# Assemblies

An assembly places parts that live in their own files and joins them with mates. The assembly
file (`.colletasm`) links to the part files by relative path: move them together. A part on
another drive or network share than the assembly cannot be linked.

## Make one

1. **File > New Assembly…**, give it a name and a folder.
2. **Insert Component** (ribbon or **Insert** menu) and pick a `.colletprt` or `.colletasm`
   file. The first component is fixed; later ones are placed to the right of what is there.
3. **Mate**: click a face, edge or vertex on each of two components, pick the mate type and
   click the green tick. Two round things suggest **Concentric**, anything else **Coincident**.
   The panel stays open for the next mate.

The components move as soon as the panel has two picks, so you see the mate
before you accept it; **Cancel** puts them back. The panel says when a mate cannot be met. To
mate to the assembly itself, choose **Front Plane**, **Top Plane**, **Right Plane** or
**Origin** under the picks.

Mate types: Coincident, Parallel, Perpendicular, Tangent, Concentric, Lock, Distance, Angle.

## Advanced and mechanical mates

Open **Advanced mates** or **Mechanical mates** in the mate panel. These mates take their picks
in order; the panel names the next one.

| Mate | What you pick | What it does |
|---|---|---|
| **Width** | Two groove walls, then a tab face or pin, and optionally the other tab face | Centres the tab in the groove |
| **Symmetric** | Two things and a plane | Keeps the two mirrored about the plane |
| **Hinge** | A pin and hole, two touching faces and, with **Angle limits**, two limit faces | Lets the part swing only, between the angles you give |
| **Slot** | A pin and the two rounded ends of the slot | Runs along the slot (**Free**), or sits at **Centred** or a **Percent along the slot** |
| **Gear** | Two round faces or edges | Turning one turns the other by the **Ratio** |
| **Rack and pinion** | The pinion and a rack edge | Ties turning to sliding by the **Pinion pitch diameter** |
| **Screw** | A screw and a nut | Ties turning to travel by the **Travel per turn** |
| **Path** | A point and the edges of a path | Keeps the point on the path |
| **Cam** | A follower and the edges of a closed outline | Keeps the follower on the cam |

- **Distance** and **Angle** have a **Limit** box with a **Minimum** and a **Maximum** in place
  of one value. A drag stops at the ends.
- Gear, rack and screw mates move nothing when you add them; they count from where the parts
  are. **Reverse** changes the direction. The panel fills the ratio and pitch diameter from
  the picks. Dragging or turning a part from the keyboard moves the others; typing a new
  position moves that part only.
- Gear angles are measured in the assembly, so a turning carrier (planetary) is not accounted
  for. Path and cam take straight and circular edges only, up to 16 in one plane.

## Move things

- Drag a component with the **left** button: it follows as far as its mates allow.
- Drag with the **right** button to turn it.
- Turn on **Stop at Collision** on the ribbon (off by default) to make a drag or turn end where
  components meet; the status line names them. Parts that already overlap are left alone.
  Contact stops just short, within 0.01 mm between flat faces and about 0.1 mm at curved ones.
  A pin that fits its hole exactly can still turn and slide, and dragged sideways with no mate
  holding it can end up to 0.1 mm in. A very fast drag can jump a very thin part.
- The tree marks components `(f)` fixed, `(-)` free to move, `(+)` over-defined, and shows the
  degrees of freedom left. A mate that cannot hold is red; hover it for the reason.

## Right-click in the view

On a component: **Mate…** (with what you clicked already picked) and the commands of its row in
the tree. On empty space: **Zoom to fit**, the standard views and **Exit Isolate**.

## The tree

Right-click a component for **Open Part** (in a new tab), **Fix/Float**, **Hide**,
**Suppress**, **Delete**, **Isolate**, the patterns below and
[**Edit in Context**](#design-a-part-in-the-assembly). Right-click a mate for **Edit** (value, alignment,
flip), **Suppress** and **Delete**; double-click also edits. The `Delete` key deletes what is
picked in the tree.

When the part has configurations, right-click the component and pick one under
**Configuration**. The tree shows it in parentheses after the name. Pattern and
mirror copies follow the component they copy.

## Patterns and mirror

Right-click a component and choose **Linear Pattern…**, **Circular Pattern…** or **Mirror…**.

- **Linear:** an assembly axis (X, Y or Z), **Spacing** and **Instances**.
- **Circular:** an axis through the assembly origin, the angle and **Instances**. With **Equal
  spacing** the angle is the total; without it, the angle between neighbours.
- **Mirror:** the **YZ**, **XZ** or **XY plane**, with an **Offset** from the origin, and the
  part axis to turn the copy over across. The copy turns about the middle of the part.

The copies are ordinary components that follow the one you started from. A pattern cannot be
made of a copy. To change a pattern, double-click its row in the tree, or right-click it and
choose **Edit Pattern**; **Delete** is in the same menu.

A mirrored copy is still the same part. For an opposite-hand part, make a new part, bring this one
into it with the [**Part** feature](features.md#bodies) with **Opposite hand** set, and insert that.

## Exploded view

**Exploded View** (ribbon or **Insert** menu) draws components apart without moving them.
Pick a component in the panel, a direction and a distance, and click **Add step**. **×**
removes a step. The view is exploded while the panel is open and **Show exploded** is ticked.

## Share it

- **File > Export > STEP** writes every component where it sits, as an assembly tree.
- **File > Export > STL**, **3MF** and **glTF for Blender** write every visible component
  where it sits, as meshes.
- **Pack and Go** (ribbon) copies the assembly and every file it links into an empty folder
  that you choose. Save the assembly first.

## Standard parts and Smart Fasteners

**Standard Part** (ribbon or **Insert** menu) places an ISO metric part: socket head cap screw
(ISO 4762), hex head screw (ISO 4017), countersunk screw (ISO 10642), hex nut (ISO 4032), plain
washer (ISO 7089), parallel pin (ISO 2338) or a deep groove ball bearing. Choose the size, and
the length for screws and pins, then click the green tick. Mate it like any component.

**Smart Fasteners** fills holes with screws:

1. Click the wall or the rim of one hole, then **Smart Fasteners** (or right-click the hole and
   choose **Smart Fasteners…**). On a counterbored hole the screw seats on the floor of the
   counterbore, wherever you click.
2. The size follows the hole (a clearance hole or a tap drill size). Set the **Length**; it is not
   worked out for you.
3. Add **Washers** or a **Nut at the far end** if you want them. **All like holes on this face**
   fills every hole of the same size that starts on the same face and goes as deep. **Flip side** puts the screw in
   from the other end; so does picking the rim at that end.
4. Click the green tick. Everything is mated, and one **Undo** removes it all.

A screw is refused if a part would cover its head. The nut goes on the far face of the last coaxial hole, so a stack of plates works; it is refused if
a part has material there. Threads are
drawn as plain cylinders. Each size is a part file in a `standard-parts` folder beside the
assembly; keep it with the assembly (Pack and Go takes it).

## Large assemblies

Collet keeps each part's display mesh on disk, so an assembly opens and drags much faster.
The first open on a computer, or after an update, still builds each different part once, and
the window waits.

## Check it

The three buttons are on the assembly ribbon. None of them changes the assembly.

- **Interference Detection**: press **Calculate** to list components that overlap, with the
  shared volume. **Treat coincidence as interference** adds pairs that only touch, **Clearance
  of** adds pairs closer than a distance, and **Selected component only** checks the one picked
  in the tree against the rest. Click a line to see just that pair; click it again for all.
- **Mass Properties**: mass, volume, centre of mass and moments of inertia, from each part's
  material (PLA if it has none). Hidden components are left out unless you ask for them.
- **Bill of Materials**: **Top-level only**, **Parts only** or **Indented**, and **Save as
  CSV…**. The part number is the part's custom property `Part Number`, else its file name; the
  `Description` property fills that column.

Suppressed and missing components are not counted.

## Design a part in the assembly

Right-click a component and choose **Edit in Context**. Its part opens in a new tab with the
other components drawn faintly around it, and **Return to Assembly** above the view takes you
back.

In a sketch of the part you can pick a straight edge, arc, circle or corner of a neighbour, with
**Convert Entities**, **Smart Dimension** or nothing active, as you pick the part's own edges.
The part keeps the reference. An edge hidden behind the part itself can be picked with
**View > Section View** on. Another copy of the same part cannot be referenced. When the neighbour or the component moves, the reference follows
the next time you come back to the part with no sketch or feature open. Save the part to see its
changes in the assembly.

While you edit a sketch, **External References** under its panel lists what follows a
neighbour. **Lock** holds a reference where it is, **Unlock** lets it follow again and **Break**
turns it into ordinary geometry. A reference whose edge or component is gone or suppressed is
marked **(lost)** and keeps its last shape; hover it for the reason.

To sketch on a neighbour's flat face, click **Sketch** with nothing selected, then click the
face. The sketch stays on that face as the neighbour moves; **External References** lists the
plane, which can be locked.

## Let the agent build one

The [agent](agent.md#assemblies) can make the parts and mate them. This has not yet been tried
with a real model.

## Layout sketch

**Layout** on the assembly ribbon opens the assembly's layout: a part of its own, made the first
time beside the assembly file as `<name> layout.colletprt`, fixed at the origin and holding
sketches only. Draw the lines, circles and points the design hangs on, and save it.

Then **Edit in Context** on any other component: in its sketches you can pick the layout's
curves and points as you pick a neighbour's edges, and they follow when the layout changes.
The layout is drawn only while you edit a part in context, not in the assembly view. There its
curves show over the part.

## Drawings

[Assembly drawings](drawings.md#assembly-drawings) are in their own chapter.
