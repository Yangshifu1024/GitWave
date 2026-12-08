package domain

// BlameLine represents one line in a file's `git blame` output.
type BlameLine struct {
	LineNo      uint32 `json:"line_no"`
	SHA         string `json:"sha"`
	Author      string `json:"author"`
	AuthorEmail string `json:"author_email"`
	Time        int64  `json:"time"`
	Content     string `json:"content"`
}
