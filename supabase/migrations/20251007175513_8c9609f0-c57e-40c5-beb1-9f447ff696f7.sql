-- Fix infinite recursion by creating security definer functions
-- Drop existing problematic policies
DROP POLICY IF EXISTS "Users can view projects they are members of" ON public.projects;
DROP POLICY IF EXISTS "Project creators and admins can update projects" ON public.projects;
DROP POLICY IF EXISTS "Users can view project members" ON public.project_members;

-- Create security definer function to check project membership
CREATE OR REPLACE FUNCTION public.is_project_member(_user_id uuid, _project_id uuid)
RETURNS boolean
LANGUAGE sql
STABLE
SECURITY DEFINER
SET search_path = public
AS $$
  SELECT EXISTS (
    SELECT 1 FROM projects WHERE id = _project_id AND created_by = _user_id
    UNION
    SELECT 1 FROM project_members WHERE project_id = _project_id AND user_id = _user_id
  );
$$;

-- Create security definer function to check if user is project admin
CREATE OR REPLACE FUNCTION public.is_project_admin(_user_id uuid, _project_id uuid)
RETURNS boolean
LANGUAGE sql
STABLE
SECURITY DEFINER
SET search_path = public
AS $$
  SELECT EXISTS (
    SELECT 1 FROM projects WHERE id = _project_id AND created_by = _user_id
    UNION
    SELECT 1 FROM project_members 
    WHERE project_id = _project_id AND user_id = _user_id AND role = 'admin'
  );
$$;

-- Recreate policies using security definer functions
CREATE POLICY "Users can view projects they are members of"
ON public.projects
FOR SELECT
USING (public.is_project_member(auth.uid(), id));

CREATE POLICY "Project creators and admins can update projects"
ON public.projects
FOR UPDATE
USING (public.is_project_admin(auth.uid(), id));

CREATE POLICY "Users can view project members"
ON public.project_members
FOR SELECT
USING (public.is_project_member(auth.uid(), project_id));

-- Create project_messages table for chat feature
CREATE TABLE public.project_messages (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  project_id uuid NOT NULL REFERENCES public.projects(id) ON DELETE CASCADE,
  user_id uuid NOT NULL REFERENCES auth.users(id) ON DELETE CASCADE,
  content text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT timezone('utc', now()),
  updated_at timestamptz NOT NULL DEFAULT timezone('utc', now())
);

-- Enable RLS on project_messages
ALTER TABLE public.project_messages ENABLE ROW LEVEL SECURITY;

-- Create RLS policies for project_messages
CREATE POLICY "Project members can view messages"
ON public.project_messages
FOR SELECT
USING (public.is_project_member(auth.uid(), project_id));

CREATE POLICY "Project members can send messages"
ON public.project_messages
FOR INSERT
WITH CHECK (
  auth.uid() = user_id AND
  public.is_project_member(auth.uid(), project_id)
);

CREATE POLICY "Users can update their own messages"
ON public.project_messages
FOR UPDATE
USING (auth.uid() = user_id);

CREATE POLICY "Users can delete their own messages"
ON public.project_messages
FOR DELETE
USING (auth.uid() = user_id);

-- Create trigger for auto-updating updated_at
CREATE TRIGGER update_project_messages_updated_at
BEFORE UPDATE ON public.project_messages
FOR EACH ROW
EXECUTE FUNCTION public.update_updated_at_column();

-- Enable realtime for project_messages
ALTER PUBLICATION supabase_realtime ADD TABLE public.project_messages;