# Drawings

[Manual contents](README.md)

A drawing is a `.colletdrw` file that shows a part or an assembly. It links to that file by
relative path, so move them together. When the model changes, the views and dimensions follow.

## A complete example: a mounting plate

![Views of the plate, with a section](images/drawing-views.png)

### The part

Model a plate 80 x 50 x 12 mm with four M5 counterbored holes 10 mm in from the edges and a
20 mm bore through the middle. Make `width`, `depth` and `thickness`
[parameters](design-data.md). Click **Material** at the top of the tree and pick
**Aluminium > Aluminium 6061-T6**. In **File > Properties…** add a `Description` property,
`Mounting plate`. **Save**: the drawing is made from the saved file.

### The sheet

1. **File > Make Drawing from Part…**, then **Create**. The drawing opens in its own tab with
   one ASME A sheet, third angle. The title block already shows the description, material
   and weight.

   The toolbar has four tabs: **View Layout** (views and sections), **Annotation**
   (dimensions, notes, symbols and balloons), **Tables** and **Sheet** (sheets, the model and
   export). The tool in use is lit. The status bar gives the sheet's paper, projection and
   scale.
2. Click **Sheet1** in the tree. Under **Sheet properties** you can set **Paper**,
   **Orientation**, **Sheet scale** (such as `1:2`) and **Projection**. Set **Paper** to
   **ASME B**: on ASME A the hole table of step 8 runs off the sheet.

### Views

3. **Standard 3 View**, then click where the front view goes, left of centre and above the
   title block. The top and right views line up with it. If a view would leave the sheet or
   cover the title block, Collet moves the three, or takes a smaller scale. A view with its own
   scale has it written under it.
4. **Section View**: click above the left pair of holes on the top view, then below them, then
   click to the right to place **SECTION A-A**.
5. **Model View > Isometric**, then click in free space. To shrink it, click it and type `1:2`
   in **View scale**.

Drag a view to move it. A projected view stays in line with its parent.

### Dimensions

6. Click the top view, then **Model Items**. The sizes you modelled appear: the 20 mm
   diameter, the R6 corners and one callout for the four holes. The 80 and 50 do not come
   across at present; add them with **Smart Dimension**.
7. **Smart Dimension**: click the left edge of the front view, then click where the 12 goes.
8. Click the top view, then **Hole Table**, and click where its top left corner goes. Each
   hole is tagged and listed with its position and size.

Drag a dimension or table to tidy it. A hole table and a hole callout say the same thing, so
a real drawing keeps one of the two: click the callout and **Delete dimension**.

![The finished drawing, on an ASME B sheet](images/drawing-part.png)

### Title block and output

9. Click a field on the sheet (**Drawn by**, **Finish** …) to fill it in under **Details**, or
   double-click it and type on the sheet.
   A field linked to a drawing property, such as **Drawn by**, shows and sets that property.
   Typing into any other linked field replaces the link on that sheet.
10. **Save**, then **Export PDF…**. **Export DXF…** and **File > Print…** work the same way.

## Assembly drawings

Make an [assembly](assemblies.md), save it, and choose **File > Make Drawing from Assembly…**.

1. **Model View > Isometric** and click to place the view.
2. Click the view, then **Parts List**, and click where its top left corner goes, well inside the
   frame: the table grows to the right of your click. Under
   **Details**, **BOM type** is **Top level only**, **Parts only** or **Indented**.
3. With the view picked, **Auto Balloon** balloons every item. **Balloon** places one: click
   the component, then where the number goes.

![An assembly drawing with a parts list and balloons](images/drawing-assembly.png)

The part number is the custom property `Part Number`, else the file name. For an exploded
view, define the [steps in the assembly](assemblies.md#exploded-view), then tick **Exploded**
on a named view (such as the isometric).

## More views

Click the parent view first for **Projected View** and **Auxiliary View** (then click an edge
to look square at). The other tools are drawn straight onto a view; the line at the top of
the sheet says what to click next, and `Esc` leaves.

| Tool | What you do |
|---|---|
| **Half Section** | Draw two legs at a right angle, then place the view |
| **Aligned Section** | Draw two legs at another angle, then place the view |
| **Broken-out Section** | Click round an area, close it, and give a depth |
| **Detail View** | Draw a circle, then place the enlarged view |
| **Crop View** | Draw a circle to keep |
| **Break View** | Choose the direction, then click the two break lines |

With a view picked, **Details** has its name, scale, orientation, **Hidden edges**, **Tangent
edges**, **Centre marks**, **Centre lines** and **Configuration**. A section view of an
assembly also has **Leave uncut**, for shafts and the like.

## Flat pattern of a sheet metal part

For a part made with the [sheet metal features](features.md#sheet-metal), or converted to sheet
metal:

1. On a drawing of the part, pick **Flat Pattern** and click where the view goes. The view shows
   the blank with its bend lines and a note on each bend: up or down, the angle and the radius.
2. With the view picked, **Details** has **Look from the other side**, **Bend notes** and
   **K-factor** (empty: the base flange's, or the conversion's).
3. **Bend Table**, with the view picked, lists the bends in a table. It takes the place of the
   notes.
4. **Smart Dimension** works on the view as on any other: overall size, holes and bend lines.

The view follows the part when you change and save it. To get the blank as a DXF for cutting,
use **Flatten** on the Sheet Metal tab instead.

## Cut list of a welded frame

For a part made with **Structural Member**:

1. On a drawing of the part, place a view, click it, then **Cut List**, and click where the
   table's top left corner goes. Each item is one profile at one length and one pair of end
   angles, with how many to saw. **Length** is the longest length along the member; the angles
   are measured from a square cut (a mitred rectangle frame reads 45°).
2. With the view picked, **Auto Balloon** puts the item number on one member of each item.
   **Balloon** places one by hand.

The list follows the part when you change and save it. Other bodies in the part are listed by
their feature's name, without a length.

## More dimensions

- **Smart Dimension** gives a length, diameter, radius, distance or angle from what you pick.
- **More Dimensions**: **Horizontal**, **Vertical**, **Angle**, **Chamfer**, **Hole Callout**
  and horizontal and vertical ordinates.
- Pick a dimension for **Prefix**, **Suffix**, **Decimal places**, **Reference** and
  **Tolerance** (**Symmetric**, **Bilateral**, **Limits** or an ISO **Fit** such as `H7`).
  Check fit values against your own tables.
- A dimension whose edge is gone turns dark red. Hover it for the reason.

## Notes and symbols

The **Annotation** tab has **Note**, **Datum**, **Geometric Tolerance**, **Surface Finish** and **Weld Symbol**,
and the **Tables** tab has **Revision Table**. Choose one and click to place it. The title block's **REV** box shows the latest revision
of the table, unless you type something else into the box. Drag it to move it, pick it to change
it in the properties, or delete it. A one-line property box is taken on `Enter` or `Tab`, not
on a click on the sheet.

## Sheets

**+** beside the sheet tabs adds a sheet. Right-click a tab to move or delete it.
**Model…** on the **Sheet** tab chooses the part or assembly again, for
example after you renamed its file.

## Sheet formats and general tolerances

A *sheet format* is the border, title block and notes of a sheet. You can make your own.

1. Click **Edit sheet format** under **Details** (or right-click the sheet or its tab).
2. Click a text or a line to pick it. Drag it to move it; drag the end of a line to reshape
   it. **Delete** removes it. **Add note** and **Add line** put down new ones.
3. **Add picture…** puts a PNG or JPEG file, such as your logo, in the middle of the sheet.
   Drag it into place, and drag the dot at its corner to resize it. The picture is kept
   inside the format, so the file is not needed afterwards. It may be up to 1 MB and 4096
   pixels a side. Pictures show in PDF and in print, not in DXF.
4. Under **Details**, a note has its **Text**, **Height**, widest width and **Field name**.
   **Insert link** adds what the title block fills in, such as the material, the sheet number
   or a property of the model.
5. Type a name in **Save format as** and click **Save format**. **Use for new drawings** also
   makes new drawings start with it.
6. **Exit sheet format** goes back to the drawing.

**Sheet format** under **Details** puts a saved format, or the **Standard** one of the paper,
on any sheet, with its paper. Undo takes each change back. Changing **Paper** afterwards keeps
a saved format's lines where they were; choose a format made for that paper.

The **General tolerances** under **Details** are what the title block states for sizes with no
tolerance of their own: for sizes written with no, one or two decimals (one, two or three in
inches), and for angles.

**Tools > Options > Drawings** sets what new drawings start with: the tolerances, sheet
format, paper and projection. Drawings already made keep their own. Saved formats are
`.colletfmt` files in the folder named on that page; copy them there to share them.

## Let the agent make and check a drawing

Ask the [agent](agent.md) or an [outside chat](mcp.md), for example "make a drawing of this
part that a shop can use". It places views and dimensions with the same commands you use. Two
read-only checks help it, and you can ask for either by name:

- **Drawing check:** which parameters and holes are dimensioned, missing or given twice, lost
  dimensions, views or text off the sheet or overlapping, sizes without a tolerance, and for an
  assembly whether there is a parts list and a balloon for every item. It compares numbers, not
  intent: read the drawing yourself before you send it.
- **Design review:** features that are hard or costly to make, such as deep or tiny holes and
  thin walls.

Drawing with a local or Claude model has not been tried yet.

## Not there yet

- DWG, and reading SolidWorks drawings.
- **Smart Dimension** can pick an edge hidden behind another face. Check what a new dimension
  holds on to before you rely on its value.
- The leader of a note or symbol cannot be moved to something else by mouse.
- Model Items skips loft and rib sketches. Free-form silhouette edges cannot be dimensioned.
- No explode lines. A balloon's leader cannot be moved to another component (delete it and
  place a new one). The hole table's origin cannot be chosen by mouse.
- Changing a view's direction or model draws every view of the sheet again, which can take a
  while on a large part.

## Units on a drawing

A drawing made from a part in another file starts in that part's units. The title block states
the drawing's units, the ones its dimensions, hole callouts and tables are written in. Change
them with **Units** in the status bar.
