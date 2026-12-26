# Algorithms

The optics, tracking and surface methods we write ourselves. Libraries are in [TECH_STACK.md](TECH_STACK.md); story IDs refer to [USER_STORIES.md](USER_STORIES.md).

There is no complete Rust equivalent of Open3D, so this is the largest part of the work.

## Optics: from images to points

| Part | Method | Story | Status |
|---|---|---|---|
| Rectification | Undistort single points, then turn both cameras to a common plane, as OpenCV's `stereoRectify` does | C-02 | In use |
| Triangulation | Depth = focal length × baseline / disparity | C-03 | In use |
| Laser line centre | Midpoint between the half-brightness edges on each image row | L-01 | In use |
| Line matching | Same rectified row, and optionally the laser plane; unclear matches are dropped | L-03 | In use for a single line |
| Line identification | Calibrated curve per line; each piece of line gets the name that fits most of its rows | X-02 | In use |
| Marker detection | Groups of bright pixels that fill an ellipse, with a contrast-weighted centre. Next to a laser line: an ellipse through the visible edge | T-01 | In use |

## Kinematics: position and movement

| Part | Method | Story | Status |
|---|---|---|---|
| Tracking | Marker matching, Kabsch alignment, outlier rejection | T-03 | In use |
| Position refinement | Bundle adjustment | T-06 | Planned |
| Turntable axis | Circle fit to marker paths | T-08 | Planned |
| Rough place of a moved object | 1,500 starting rotations, each slid into place with a few spots; the 12 best are fitted in detail | A-02 | In use |
| Exact place | Iterative closest points: distance along the average direction of both surfaces, far pairs count less, three detail levels | A-01 | In use |
| Place from three clicks | The two triangles are laid on each other, then fitted exactly from there and from 6 slightly turned starts. The clicks must stay within 5 mm of each other. Otherwise they choose the nearest of the possible places, if it is clearly nearer than the next one | A-08 | In use |
| Possible places of a symmetric part | As for the rough place, with the 32 best ones, and with the outline of each scan pressed onto its plate as the face it stood on. Places where a scan would reach below a plate are left out, and so are those with less than 80% of the best one's shared surface | A-12 | In use |
| All positions together | One system of equations for all pairs of positions that share surface, repeated until nothing moves; the first position stays. When less than 3% of the surface resists the easiest movement, the faces on the plates are used too | A-06 | In use |
| Own axes of a part | Faces and walls propose directions; the three square ones that explain most of the surface win and are fitted to it. Otherwise the axis a round shape can turn around, or the spread of the points as a guess. Holes count as the missing underside | A-10 | In use |
| Origin from faces | All surface within 0.2 mm and 15 degrees of a plane around the clicked place, followed outwards from 1.5 mm to the whole part. It is round, and refused, when over 30% of the change in direction follows from the place | A-13 | In use |
| Origin from mirror planes | The surface is mirrored at the middle of each of its own axes and fitted to itself like another scan; the plane is halfway. At least 70% must have a mirror image | A-13 | In use |
| Certainty | Refused when a second place has over 80% of the best one's shared surface, or when less than 3% of the surface resists the easiest movement | A-03 | In use |

## Surfaces: from points to a model

| Part | Method | Story | Status |
|---|---|---|---|
| Merging scans | Point-based: points are averaged in cubes, then each new point moves to the surface of its neighbours. Neighbours that face another way hardly count, which keeps edges sharp; scans with less noise count more | M-01, M-02, A-07 | In use |
| Mesh | To choose with real data, such as marching cubes | M-03 | Not chosen |
| Mesh simplification | To try first: SolidCore's mesh reduction code (Apache 2.0) | M-05 | Planned |
