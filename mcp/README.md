# CineCore MCP

MCP là stdio JSON-RPC không phụ thuộc npm. CineCore 0.9 có hai profile.

- CINECORE_MCP_MODE=plan chỉ hiện doctor, Studio genres, Studio init/plan/check, catalog index và discovery offline.
- CINECORE_MCP_MODE=all hiện thêm tool legacy và Studio export. Export có thể probe media, render graphic và tạo draft.

Planning không giải mã video/audio, không tải mạng, không gọi model và không tự duyệt quyền. studio-discover chỉ gửi query đã duyệt khi online=true, giới hạn request và trả auto_approved=0. Mọi candidate là unchecked.

MCP config cần command node, args mcp/cinecore-mcp.mjs, CINECORE_HOME và CINECORE_MCP_MODE=plan.

MCP mặc định loại OPENAI_API_KEY và GEMINI_API_KEY khỏi tiến trình con. Backend cloud cần CINECORE_ALLOW_CLOUD_AI=1 và model cụ thể. Kết quả REVIEW hoặc BLOCK vẫn trả JSON có cấu trúc.
