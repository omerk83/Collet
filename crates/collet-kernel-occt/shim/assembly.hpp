// An assembly written to STEP with its tree (XCAF): included by shim.cpp after its helpers.
// Numbers: the count of products, then per product 0 (a part), a count and body handles, or
// 1 (an assembly), a count and per copy the product's index and a placement (the rotation by
// rows, then the translation). The bytes hold the names, one a line, in the same order.

void export_assembly(Kernel& k, In& in, const std::string& names, Out& out) {
  std::istringstream lines(names);
  auto               name = [&lines](const TDF_Label& label) {
    std::string text;
    if (!std::getline(lines, text)) fail(INVALID, "a name is missing");
    TDataStd_Name::Set(label, TCollection_ExtendedString(text.c_str(), true));
  };

  occ::handle<TDocStd_Document>  doc = new TDocStd_Document("BinXCAF");
  occ::handle<XCAFDoc_ShapeTool> tool = XCAFDoc_DocumentTool::ShapeTool(doc->Main());
  XCAFDoc_ShapeTool::SetAutoNaming(false);
  BRep_Builder           builder;
  std::vector<TDF_Label> products;
  int                    count = in.count();
  if (count < 1) fail(INVALID, "there is nothing to write");
  for (int i = 0; i < count; ++i) {
    bool assembly = in.num() != 0.0;
    int  parts = in.count();
    if (parts < 1) fail(INVALID, "a part or assembly is empty");
    TDF_Label label;
    if (!assembly) {
      TopoDS_Shape shape;
      if (parts == 1) {
        shape = k.get(in.num()).shape;
      } else {
        TopoDS_Compound compound;
        builder.MakeCompound(compound);
        for (int b = 0; b < parts; ++b) builder.Add(compound, k.get(in.num()).shape);
        shape = compound;
      }
      // A new label of its own, also when two products hold the same shape.
      label = tool->NewShape();
      tool->SetShape(label, shape);
      name(label);
    } else {
      label = tool->NewShape();
      name(label);
      for (int c = 0; c < parts; ++c) {
        int definition = in.count();
        if (definition >= i) fail(INVALID, "a product is used before it is listed");
        double m[12];
        for (double& v : m) v = in.num();
        gp_Trsf t;
        t.SetValues(m[0], m[1], m[2], m[9], m[3], m[4], m[5], m[10], m[6], m[7], m[8], m[11]);
        if (t.IsNegative()) fail(INVALID, "a copy in an assembly cannot be mirrored");
        name(tool->AddComponent(label, products[definition], TopLoc_Location(t)));
      }
    }
    products.push_back(label);
  }
  tool->UpdateAssemblies();

  STEPCAFControl_Writer writer;
  writer.SetNameMode(true);
  if (!writer.Transfer(products.back(), STEPControl_AsIs)) {
    fail(FAILED, "the assembly could not be written as STEP");
  }
  std::ostringstream stream;
  if (writer.WriteStream(stream) != IFSelect_RetDone) {
    fail(FAILED, "the STEP file could not be written");
  }
  out.bytes = stream.str();
}
