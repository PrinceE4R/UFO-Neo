// Universal File Opener (UFO) - Neo
// Native OpenCASCADE (OCCT) BRepMesh_IncrementalMesh C++ Bridge
// Uses OpenCASCADE STEPControl_Reader / IGESControl_Reader / BRepTools +
// BRepMesh_IncrementalMesh (parallel adaptive deflection) + exact analytical
// surface normals via BRepGProp_Face::Normal (SurfacePsycho / STEPper quality).

#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <cmath>
#include <vector>
#include <string>
#include <algorithm>
#include <initializer_list>

#include <Standard.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Shape.hxx>
#include <TopoDS_Face.hxx>
#include <TopExp_Explorer.hxx>
#include <TopLoc_Location.hxx>
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <BRepTools.hxx>
#include <BRepGProp_Face.hxx>
#include <BRepMesh_IncrementalMesh.hxx>
#include <Poly_Triangulation.hxx>
#include <BRepBndLib.hxx>
#include <Bnd_Box.hxx>
#include <STEPControl_Reader.hxx>
#include <IGESControl_Reader.hxx>
#include <IFSelect_ReturnStatus.hxx>
#include <Message.hxx>
#include <Message_Messenger.hxx>
#include <gp_Pnt.hxx>
#include <gp_Pnt2d.hxx>
#include <gp_Vec.hxx>
#include <gp_Trsf.hxx>

extern "C" {

struct UfoOcctMesh {
    float* positions;    // 3 * vertex_count
    float* normals;      // 3 * vertex_count
    uint32_t* indices;   // 3 * triangle_count
    uint32_t vertex_count;
    uint32_t index_count;
    uint32_t face_count;
    int32_t status;      // 0 = OK, non-zero = error
};

void ufo_occt_free_mesh(UfoOcctMesh* mesh) {
    if (!mesh) return;
    std::free(mesh->positions);
    std::free(mesh->normals);
    std::free(mesh->indices);
    mesh->positions = nullptr;
    mesh->normals = nullptr;
    mesh->indices = nullptr;
    mesh->vertex_count = 0;
    mesh->index_count = 0;
    mesh->face_count = 0;
}

// format_kind: 0 = STEP, 1 = IGES, 2 = BREP
UfoOcctMesh ufo_occt_tessellate_file(
    const char* filepath,
    int32_t format_kind,
    double linear_deflection,
    double angular_deflection
) {
    UfoOcctMesh out{};
    out.status = -1;
    if (!filepath || filepath[0] == '\0') {
        return out;
    }

    try {
        // Silence noisy OCCT console logging
        Message::DefaultMessenger()->ChangePrinters().Clear();

        TopoDS_Shape shape;
        if (format_kind == 0) {
            STEPControl_Reader reader;
            if (reader.ReadFile(filepath) != IFSelect_RetDone) {
                out.status = -2;
                return out;
            }
            reader.TransferRoots();
            shape = reader.OneShape();
        } else if (format_kind == 1) {
            IGESControl_Reader reader;
            if (reader.ReadFile(filepath) != IFSelect_RetDone) {
                out.status = -3;
                return out;
            }
            reader.TransferRoots();
            shape = reader.OneShape();
        } else if (format_kind == 2) {
            BRep_Builder builder;
            if (!BRepTools::Read(shape, filepath, builder)) {
                out.status = -4;
                return out;
            }
        } else {
            out.status = -5;
            return out;
        }

        if (shape.IsNull()) {
            out.status = -6;
            return out;
        }

        // Compute bounding box for adaptive FreeCAD/STEPper-grade deflection
        Bnd_Box bbox;
        BRepBndLib::Add(shape, bbox);
        double lin_def = linear_deflection;
        if (lin_def <= 0.0) {
            if (!bbox.IsVoid()) {
                double xmin, ymin, zmin, xmax, ymax, zmax;
                bbox.Get(xmin, ymin, zmin, xmax, ymax, zmax);
                double dx = xmax - xmin, dy = ymax - ymin, dz = zmax - zmin;
                double diag = std::sqrt(dx * dx + dy * dy + dz * dz);
                lin_def = std::max(diag * 0.0012, 1e-4);
            } else {
                lin_def = 0.05;
            }
        }
        double ang_def = angular_deflection > 0.0 ? angular_deflection : 0.25;

        // Clean any stale triangulation & run OCCT's parallel BRepMesh_IncrementalMesh
        BRepTools::Clean(shape);
        BRepMesh_IncrementalMesh mesher(shape, lin_def, Standard_False, ang_def, Standard_True);
        mesher.Perform();

        std::vector<float> positions;
        std::vector<float> normals;
        std::vector<uint32_t> indices;
        uint32_t face_count = 0;

        for (TopExp_Explorer exp(shape, TopAbs_FACE); exp.More(); exp.Next()) {
            const TopoDS_Face& face = TopoDS::Face(exp.Current());
            TopLoc_Location loc;
            Handle(Poly_Triangulation) tri = BRep_Tool::Triangulation(face, loc);
            if (tri.IsNull()) continue;

            const Standard_Integer nb_nodes = tri->NbNodes();
            const Standard_Integer nb_tris = tri->NbTriangles();
            if (nb_nodes <= 0 || nb_tris <= 0) continue;

            ++face_count;
            const uint32_t base_v = static_cast<uint32_t>(positions.size() / 3);
            const gp_Trsf trsf = loc.Transformation();
            const bool reversed = (face.Orientation() == TopAbs_REVERSED);
            const bool has_uv = tri->HasUVNodes();
            BRepGProp_Face gprop(face);

            positions.reserve(positions.size() + static_cast<size_t>(nb_nodes) * 3);
            normals.reserve(normals.size() + static_cast<size_t>(nb_nodes) * 3);
            indices.reserve(indices.size() + static_cast<size_t>(nb_tris) * 3);

            bool any_missing_analytical = false;
            for (Standard_Integer i = 1; i <= nb_nodes; ++i) {
                gp_Pnt pt = tri->Node(i).Transformed(trsf);
                positions.push_back(static_cast<float>(pt.X()));
                positions.push_back(static_cast<float>(pt.Y()));
                positions.push_back(static_cast<float>(pt.Z()));

                bool got_n = false;
                if (has_uv) {
                    gp_Pnt2d uv = tri->UVNode(i);
                    gp_Pnt p_eval;
                    gp_Vec n_eval;
                    gprop.Normal(uv.X(), uv.Y(), p_eval, n_eval);
                    double nlen = n_eval.Magnitude();
                    if (nlen > 1e-10) {
                        n_eval.Normalize();
                        normals.push_back(static_cast<float>(n_eval.X()));
                        normals.push_back(static_cast<float>(n_eval.Y()));
                        normals.push_back(static_cast<float>(n_eval.Z()));
                        got_n = true;
                    }
                }
                if (!got_n) {
                    normals.push_back(0.0f);
                    normals.push_back(0.0f);
                    normals.push_back(0.0f);
                    any_missing_analytical = true;
                }
            }

            for (Standard_Integer t = 1; t <= nb_tris; ++t) {
                Standard_Integer n1, n2, n3;
                tri->Triangle(t).Get(n1, n2, n3);
                uint32_t i0 = base_v + static_cast<uint32_t>(n1 - 1);
                uint32_t i1 = base_v + static_cast<uint32_t>(reversed ? (n3 - 1) : (n2 - 1));
                uint32_t i2 = base_v + static_cast<uint32_t>(reversed ? (n2 - 1) : (n3 - 1));

                indices.push_back(i0);
                indices.push_back(i1);
                indices.push_back(i2);

                if (any_missing_analytical) {
                    float ax = positions[i1 * 3 + 0] - positions[i0 * 3 + 0];
                    float ay = positions[i1 * 3 + 1] - positions[i0 * 3 + 1];
                    float az = positions[i1 * 3 + 2] - positions[i0 * 3 + 2];
                    float bx = positions[i2 * 3 + 0] - positions[i0 * 3 + 0];
                    float by = positions[i2 * 3 + 1] - positions[i0 * 3 + 1];
                    float bz = positions[i2 * 3 + 2] - positions[i0 * 3 + 2];
                    float nx = ay * bz - az * by;
                    float ny = az * bx - ax * bz;
                    float nz = ax * by - ay * bx;
                    for (uint32_t vi : {i0, i1, i2}) {
                        float cur_len2 = normals[vi * 3 + 0] * normals[vi * 3 + 0]
                                       + normals[vi * 3 + 1] * normals[vi * 3 + 1]
                                       + normals[vi * 3 + 2] * normals[vi * 3 + 2];
                        if (cur_len2 < 0.5f) {
                            normals[vi * 3 + 0] += nx;
                            normals[vi * 3 + 1] += ny;
                            normals[vi * 3 + 2] += nz;
                        }
                    }
                }
            }
        }

        if (positions.empty() || indices.empty()) {
            out.status = -7;
            return out;
        }

        const size_t vcount = positions.size() / 3;
        for (size_t v = 0; v < vcount; ++v) {
            float nx = normals[v * 3 + 0];
            float ny = normals[v * 3 + 1];
            float nz = normals[v * 3 + 2];
            float len = std::sqrt(nx * nx + ny * ny + nz * nz);
            if (len > 1e-8f) {
                normals[v * 3 + 0] = nx / len;
                normals[v * 3 + 1] = ny / len;
                normals[v * 3 + 2] = nz / len;
            } else {
                normals[v * 3 + 0] = 0.0f;
                normals[v * 3 + 1] = 1.0f;
                normals[v * 3 + 2] = 0.0f;
            }
        }

        out.positions = static_cast<float*>(std::malloc(positions.size() * sizeof(float)));
        out.normals = static_cast<float*>(std::malloc(normals.size() * sizeof(float)));
        out.indices = static_cast<uint32_t*>(std::malloc(indices.size() * sizeof(uint32_t)));
        if (!out.positions || !out.normals || !out.indices) {
            ufo_occt_free_mesh(&out);
            out.status = -8;
            return out;
        }

        std::memcpy(out.positions, positions.data(), positions.size() * sizeof(float));
        std::memcpy(out.normals, normals.data(), normals.size() * sizeof(float));
        std::memcpy(out.indices, indices.data(), indices.size() * sizeof(uint32_t));
        out.vertex_count = static_cast<uint32_t>(vcount);
        out.index_count = static_cast<uint32_t>(indices.size());
        out.face_count = face_count;
        out.status = 0;
        return out;
    } catch (...) {
        out.status = -99;
        return out;
    }
}

} // extern "C"
