
#pragma once

#include "Option.hpp"
#include <vector>

namespace scene {

class VideoTab : public OptionTabBase {
	public:
		VideoTab(const ManagerAccessorPtr& manager_accessor);
};

class SelectorItem : public OptionItemBase {
	public:
		typedef std::function<int(void)> IndexGetter;
		typedef std::function<void(int)> IndexSetter;

		SelectorItem(const tstring& name,
			const std::vector<tstring>& values,
			const tstring& disabled_text,
			const IndexGetter& getter,
			const IndexSetter& setter,
			const ManagerAccessorPtr& manager_accessor);
		void Update();
		void ProcessInput(InputManager*);
		void Draw();
		int height() const;

	private:
		void DrawButton(int left, int width, const tstring& text, bool active, bool hover);

		tstring name_;
		std::vector<tstring> values_;
		tstring disabled_text_;
		IndexGetter getter_;
		IndexSetter setter_;
		int value_width_;
		bool hover_prev_, hover_next_;
		std::array<ImageHandlePtr, 4> bg_image_handle_;
};

}
