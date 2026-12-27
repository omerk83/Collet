//! Operations too long to sit in the `ModelingApi` implementation itself.

use super::*;

impl Builder<'_> {
    pub(super) fn extrude_up_to_next_on(
        &mut self,
        sketch: &Sketch,
        regions: &[Region],
        extent: Extent,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        let part = self.part.clone();
        let [target] = part[..] else {
            return Err(FeatureError::invalid(if part.is_empty() {
                "end: up to next needs a body ahead of the sketch"
            } else {
                "end: up to next works with one body in the part; use up to surface or through all"
            }));
        };
        let Slot::Part(target_body) = self.slot(target)? else {
            return Err(FeatureError::invalid("up to next needs a body of the part"));
        };
        let target_body = target_body.clone();
        // In a pattern's copy the prism is moved as it is made, so the sketch plane moves
        // with it, and it runs further: the copy may lie further from the wall than the
        // seed, whose extent this is.
        let mut extent = extent;
        let mut origin = sketch.plane.origin;
        let mut normal = sketch.plane.normal;
        if let Some((motion, _)) = self.replay {
            origin = motion.point(origin);
            normal = motion.direction(normal);
            let further = self.part_bounds().map_or(0.0, |(low, high)| {
                (0..3)
                    .map(|k| (high[k] - low[k]).powi(2))
                    .sum::<f64>()
                    .sqrt()
            });
            if extent.to.abs() >= extent.from.abs() {
                extent.to += further.copysign(extent.to);
            } else {
                extent.from += further.copysign(extent.from);
            }
        }
        // Through the part, then cut back to the first body met: the piece that still touches
        // the sketch plane is what lies between the sketch and the next thing.
        let prisms = self.extrude(sketch, regions, extent)?;
        let mut made = Vec::new();
        for prism in prisms {
            self.check_cancelled()?;
            let (prism_id, prism_names, prism_volume) = {
                let (id, names, _) = self.parts_of(prism)?;
                let volume = self
                    .site
                    .kernel
                    .mass_properties(id)
                    .map_err(|e| FeatureError::kernel(e.to_string()))?
                    .volume;
                (id, names.clone(), volume)
            };
            let out = self
                .site
                .kernel
                .boolean(BoolOp::Subtract, prism_id, &[target_body.kernel])
                .map_err(|e| FeatureError::kernel(e.to_string()))?;
            self.warnings.extend(out.warnings);
            self.created.extend(out.bodies.iter().map(|b| b.id));
            let mut kept = Vec::new();
            for piece in out.bodies {
                let topology = self
                    .site
                    .kernel
                    .topology(piece.id)
                    .map_err(|e| FeatureError::kernel(e.to_string()))?;
                if touches_plane(&topology, &origin, &normal) {
                    kept.push(piece);
                }
            }
            let mut volume = 0.0;
            for piece in &kept {
                volume += self
                    .site
                    .kernel
                    .mass_properties(piece.id)
                    .map_err(|e| FeatureError::kernel(e.to_string()))?
                    .volume;
            }
            if kept.is_empty() {
                return Err(FeatureError::invalid(
                    "end: up to next found no free space at the sketch; it lies inside the body",
                ));
            }
            if volume >= prism_volume * (1.0 - 1e-9) {
                return Err(FeatureError::invalid(
                    "end: up to next found nothing ahead of the sketch; reverse the direction, or \
                     use blind",
                ));
            }
            let none = BTreeMap::new();
            for piece in kept {
                let loose = self.adopt(
                    piece,
                    &none,
                    false,
                    &[&prism_names, &target_body.names],
                    None,
                )?;
                made.push(self.push(Slot::Loose(Box::new(loose))));
            }
        }
        Ok(made)
    }

    pub(super) fn draft_swept_on(
        &mut self,
        bodies: &[BodyRef],
        neutral: Plane,
        angle: f64,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.check_cancelled()?;
        if !(angle.abs() > 0.0 && angle.abs() < std::f64::consts::FRAC_PI_2) {
            return Err(FeatureError::invalid(
                "a draft angle must be between 0 and 90 degrees",
            ));
        }
        let mut made = Vec::with_capacity(bodies.len());
        for body in bodies {
            let (id, names, topology) = {
                let (id, names, topology) = self.parts_of(*body)?;
                (id, names.clone(), topology.clone())
            };
            if !matches!(self.slot(*body)?, Slot::Loose(_)) {
                return Err(FeatureError::invalid(
                    "only bodies this feature made can be drafted this way",
                ));
            }
            let sides: Vec<FaceId> = topology
                .faces
                .iter()
                .enumerate()
                .filter(|(_, face)| match face.surface {
                    Surface::Plane { normal, .. } => {
                        let along: f64 = (0..3).map(|k| normal[k] * neutral.normal[k]).sum();
                        along.abs() < 1.0 - 1e-9
                    }
                    _ => true,
                })
                .map(|(i, _)| FaceId(i as u32))
                .collect();
            if sides.is_empty() {
                return Err(FeatureError::invalid("there are no sides to draft"));
            }
            let out = self
                .site
                .kernel
                .draft(id, &sides, &neutral, angle)
                .map_err(from_kernel)?;
            self.warnings.extend(out.warnings);
            self.created.extend(out.bodies.iter().map(|b| b.id));
            for result in &out.bodies {
                if let Ok(validity) = self.site.kernel.check(result.id)
                    && !(validity.valid && validity.closed)
                {
                    return Err(FeatureError::kernel(
                        "the kernel built a body that is not a valid closed solid; the angle is too large for this shape",
                    ));
                }
            }
            let none = BTreeMap::new();
            for result in out.bodies {
                let loose = self.adopt(result, &none, false, &[&names], None)?;
                made.push(self.push(Slot::Loose(Box::new(loose))));
            }
            self.slots[body.0 as usize] = Slot::Gone;
        }
        Ok(made)
    }

    pub(super) fn split_on(
        &mut self,
        target: BodyRef,
        plane: Plane,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.check_cancelled()?;
        let Some(place) = self.part.iter().position(|r| *r == target) else {
            return Err(FeatureError::invalid(
                "the target of a split must be one of the part's bodies",
            ));
        };
        let Slot::Part(body) = self.slot(target)? else {
            return Err(FeatureError::invalid(
                "the target of a split must be one of the part's bodies",
            ));
        };
        let body = body.clone();
        let out = self
            .site
            .kernel
            .split(body.kernel, &plane)
            .map_err(|e| FeatureError::kernel(e.to_string()))?;
        let results = self.continue_body(&body, out.bodies, &[&body.names])?;
        self.part.splice(place..=place, results.iter().copied());
        self.slots[target.0 as usize] = Slot::Gone;
        Ok(results)
    }

    pub(super) fn split_with_on(
        &mut self,
        target: BodyRef,
        tools: &[BodyRef],
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.check_cancelled()?;
        let not_in_part =
            || FeatureError::invalid("the target of a split must be one of the part's bodies");
        let place = self
            .part
            .iter()
            .position(|r| *r == target)
            .ok_or_else(not_in_part)?;
        let Slot::Part(body) = self.slot(target)? else {
            return Err(not_in_part());
        };
        let body = body.clone();
        let mut kernel_tools = Vec::with_capacity(tools.len());
        let mut tables: Vec<NameTable> = vec![body.names.clone()];
        for tool in tools {
            let (id, names, _) = self.parts_of(*tool)?;
            kernel_tools.push(id);
            tables.push(names.clone());
        }
        // Both halves of the same body, so both keep its names.
        let mut pieces = Vec::new();
        for op in [BoolOp::Subtract, BoolOp::Intersect] {
            let out = self
                .site
                .kernel
                .boolean(op, body.kernel, &kernel_tools)
                .map_err(from_kernel)?;
            self.warnings.extend(out.warnings);
            self.created.extend(out.bodies.iter().map(|b| b.id));
            if out.bodies.is_empty() {
                return Err(FeatureError::invalid("the sketch does not cut the body"));
            }
            pieces.extend(out.bodies);
        }
        let inputs: Vec<&NameTable> = tables.iter().collect();
        let results = self.continue_body(&body, pieces, &inputs)?;
        self.part.splice(place..=place, results.iter().copied());
        self.slots[target.0 as usize] = Slot::Gone;
        Ok(results)
    }

    pub(super) fn shell_on(
        &mut self,
        faces: &[(BodyRef, Named)],
        thickness: f64,
    ) -> Result<(), FeatureError> {
        self.check_cancelled()?;
        let (target, mut ids) = if faces.is_empty() {
            match self.part.as_slice() {
                [] => return Err(FeatureError::invalid("there is no body to shell")),
                [only] => (*only, Vec::new()),
                _ => {
                    return Err(FeatureError::invalid(
                        "select at least one face to choose which body to shell",
                    ));
                }
            }
        } else {
            let mut by_body: BTreeMap<BodyRef, Vec<FaceId>> = BTreeMap::new();
            for (body, entity) in faces {
                let Named::Face(face) = entity else {
                    return Err(FeatureError::invalid("only faces can be opened by a shell"));
                };
                by_body.entry(*body).or_default().push(*face);
            }
            if by_body.len() > 1 {
                return Err(FeatureError::invalid(
                    "all faces of a shell must belong to one body",
                ));
            }
            let (target, ids) = by_body
                .into_iter()
                .next()
                .ok_or_else(|| FeatureError::invalid("there is no body to shell"))?;
            (target, ids)
        };
        ids.sort();
        ids.dedup();
        let place = self.part.iter().position(|r| *r == target);
        let (Some(place), Slot::Part(body)) = (place, self.slot(target)?) else {
            return Err(FeatureError::invalid(
                "only faces of the part's bodies can be shelled",
            ));
        };
        let body = body.clone();
        let out = self
            .site
            .kernel
            .shell(body.kernel, &ids, thickness)
            .map_err(from_kernel)?;
        self.warnings.extend(out.warnings);
        self.created.extend(out.bodies.iter().map(|b| b.id));
        if out.bodies.is_empty() {
            return Err(FeatureError::kernel(
                "the kernel produced no body; the faces or the thickness do not allow this shell"
                    .to_owned(),
            ));
        }
        for made in &out.bodies {
            if let Ok(validity) = self.site.kernel.check(made.id)
                && !(validity.valid && validity.closed)
            {
                return Err(FeatureError::kernel(
                    "the kernel built a body that is not a valid closed solid; the faces or the thickness do not allow this shell"
                        .to_owned(),
                ));
            }
        }
        let has_offset = out.bodies.iter().any(|made| {
            made.history.faces.iter().any(|f| {
                f.origins
                    .iter()
                    .any(|o| matches!(o, Origin::OffsetOf { .. }))
            })
        });
        if !has_offset {
            return Err(FeatureError::kernel(
                "the thickness is too large to hollow this body; no inner wall faces were produced"
                    .to_owned(),
            ));
        }
        let results = self.continue_body(&body, out.bodies, &[&body.names])?;
        self.part.splice(place..=place, results.iter().copied());
        self.slots[target.0 as usize] = Slot::Gone;
        Ok(())
    }

    pub(super) fn import_step_on(
        &mut self,
        file: &str,
        order: &[String],
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.check_cancelled()?;
        let text = self.step_text(file)?;
        let ids = self
            .site
            .kernel
            .import(ExchangeFormat::Step, text.as_bytes())
            .map_err(|e| from_kernel_or(e, "the STEP file could not be read"))?;
        // Register every body before naming any, so that a failure releases them all.
        self.created.extend(ids.iter().copied());
        if ids.is_empty() {
            return Err(FeatureError::invalid("the STEP file has no solid bodies"));
        }
        let mut found = Vec::with_capacity(ids.len());
        for id in ids {
            let topology = self.site.kernel.topology(id).map_err(from_kernel)?;
            let named = imported_names(self.site.feature, &topology);
            found.push((id, topology, named));
        }
        let fingerprints: Vec<&str> = found
            .iter()
            .map(|(_, _, n)| n.fingerprint.as_str())
            .collect();
        let (sequence, unlisted) = body_order(&fingerprints, order);
        if unlisted > 0 {
            self.warnings.push(format!(
                "{unlisted} body(ies) of the STEP file are not in the order recorded at import                  and follow the others"
            ));
        }
        let mut slots: Vec<Option<_>> = found.into_iter().map(Some).collect();
        let mut made = Vec::with_capacity(slots.len());
        for index in sequence {
            let Some((id, topology, named)) = slots[index].take() else {
                continue;
            };
            self.warnings.extend(named.warnings.iter().cloned());
            let faces = named
                .names
                .into_iter()
                .zip(named.verified)
                .map(|(name, verified)| FaceEntry { name, verified })
                .collect();
            let names = NameTable::build(faces, BTreeMap::new(), &topology).map_err(|e| {
                FeatureError::kernel(format!("the imported faces could not be named: {e}"))
            })?;
            made.push(self.push(Slot::Loose(Box::new(Loose {
                kernel: id,
                names,
                topology,
            }))));
        }
        Ok(made)
    }
}
