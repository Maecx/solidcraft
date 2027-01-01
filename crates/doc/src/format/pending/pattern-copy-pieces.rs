//! A Pattern or Mirror of features saves `copy_pieces` once a cut it copies leaves a copy in pieces:
//! for each name in `body_names` the feature that made the body copied, the number of the copy and a
//! face that only this piece of the copy has, as `[1, 2, "F3:+x@F7.2"]` (#39993). The first piece of a
//! copy is the one that has the copy's name; a copy in one piece has `""` for the face. So each body
//! keeps its name when the cut later leaves another piece of each copy. An older design has no such
//! entries: it opens with the names it was saved with, read by their places as before, and the entries
//! are stored the first time the feature is built, so no step is needed. The last release warns about
//! the newer format, keeps the entries and reads the names by their places, so an edit there can still
//! move a name to another body.
